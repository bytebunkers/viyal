//! AOT (Ahead-of-Time) compilation engine — used by `viyal build --release`.

use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::FunctionBuilderContext;
use cranelift_module::Module;
use cranelift_native;
use cranelift_object::{ObjectBuilder, ObjectModule};

use mir::ir::MirProgram;

use std::path::Path;
use std::process::Command;

use crate::translator::compile_mir_program;

const VIYAL_RT_SHIM_C: &str = r#"#include <stdio.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <math.h>
#include <time.h>

int64_t print(int64_t val) {
    printf("%lld\n", (long long)val);
    return 0;
}

int64_t print_f64(double val) {
    printf("%g\n", val);
    return 0;
}

int64_t print_bool(int8_t val) {
    printf("%s\n", val ? "true" : "false");
    return 0;
}

int64_t print_str(const char* s) {
    if (!s) {
        printf("null\n");
    } else {
        printf("%s\n", s);
    }
    return 0;
}

char* viyal_str_concat(const char* a, const char* b) {
    const char* sa = a ? a : "";
    const char* sb = b ? b : "";
    size_t la = strlen(sa), lb = strlen(sb);
    char* out = (char*)malloc(la + lb + 1);
    memcpy(out, sa, la);
    memcpy(out + la, sb, lb + 1);
    return out;
}

int8_t viyal_str_eq(const char* a, const char* b) {
    if (!a && !b) return 1;
    if (!a || !b) return 0;
    return strcmp(a, b) == 0 ? 1 : 0;
}

int64_t viyal_str_len(const char* s) {
    return s ? (int64_t)strlen(s) : 0;
}

int8_t viyal_str_contains(const char* s, const char* sub) {
    if (!s || !sub) return 0;
    return strstr(s, sub) != NULL ? 1 : 0;
}

int64_t viyal_math_abs(int64_t x) { return x < 0 ? -x : x; }
int64_t viyal_math_min(int64_t a, int64_t b) { return a < b ? a : b; }
int64_t viyal_math_max(int64_t a, int64_t b) { return a > b ? a : b; }
double viyal_math_sqrt(double x) { return sqrt(x); }
double viyal_math_pow(double a, double b) { return pow(a, b); }
double viyal_math_floor(double x) { return floor(x); }
double viyal_math_ceil(double x) { return ceil(x); }

int8_t viyal_fs_exists(const char* path) {
    if (!path) return 0;
    FILE* f = fopen(path, "rb");
    if (f) { fclose(f); return 1; }
    return 0;
}

int64_t viyal_fs_writeText(const char* path, const char* content) {
    if (!path || !content) return -1;
    FILE* f = fopen(path, "wb");
    if (!f) return -1;
    fputs(content, f);
    fclose(f);
    return 0;
}

char* viyal_fs_readText(const char* path) {
    if (!path) return "";
    FILE* f = fopen(path, "rb");
    if (!f) return "";
    fseek(f, 0, SEEK_END);
    long len = ftell(f);
    fseek(f, 0, SEEK_SET);
    char* buf = (char*)malloc((size_t)len + 1);
    if (len > 0) fread(buf, 1, (size_t)len, f);
    buf[len] = '\0';
    fclose(f);
    return buf;
}

int64_t viyal_time_nowMillis(void) {
    return (int64_t)time(NULL) * 1000;
}

int64_t viyal_os_exit(int64_t code) {
    exit((int)code);
    return 0;
}

typedef struct {
    int64_t len;
    int64_t cap;
    char** keys;
    int64_t* vals;
} ViyalMap;

int64_t viyal_map_new(int64_t cap) {
    ViyalMap* m = (ViyalMap*)malloc(sizeof(ViyalMap));
    m->len = 0;
    m->cap = cap > 4 ? cap : 4;
    m->keys = (char**)malloc(sizeof(char*) * (size_t)m->cap);
    m->vals = (int64_t*)malloc(sizeof(int64_t) * (size_t)m->cap);
    return (int64_t)(uintptr_t)m;
}

int64_t viyal_map_set(int64_t ptr, const char* key, int64_t val) {
    ViyalMap* m = (ViyalMap*)(uintptr_t)ptr;
    if (!m || !key) return 0;
    for (int64_t i = 0; i < m->len; i++) {
        if (strcmp(m->keys[i], key) == 0) {
            m->vals[i] = val;
            return val;
        }
    }
    if (m->len >= m->cap) {
        m->cap *= 2;
        m->keys = (char**)realloc(m->keys, sizeof(char*) * (size_t)m->cap);
        m->vals = (int64_t*)realloc(m->vals, sizeof(int64_t) * (size_t)m->cap);
    }
    m->keys[m->len] = viyal_str_concat(key, "");
    m->vals[m->len] = val;
    m->len++;
    return val;
}

int64_t viyal_map_get(int64_t ptr, const char* key) {
    ViyalMap* m = (ViyalMap*)(uintptr_t)ptr;
    if (!m || !key) return 0;
    for (int64_t i = 0; i < m->len; i++) {
        if (strcmp(m->keys[i], key) == 0) {
            return m->vals[i];
        }
    }
    return 0;
}
"#;

/// Compile a `MirProgram` to a standalone native executable file.
pub fn compile_aot(program: &MirProgram, output_path: &Path) -> Result<(), String> {
    let mut flag_builder = settings::builder();
    flag_builder.set("opt_level", "speed").unwrap();
    let isa_builder = cranelift_native::builder()
        .map_err(|e| format!("Failed to detect host ISA for AOT: {}", e))?;
    let isa = isa_builder
        .finish(settings::Flags::new(flag_builder))
        .map_err(|e| format!("Failed to build ISA: {}", e))?;

    let name = output_path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    let obj_builder =
        ObjectBuilder::new(isa, name, cranelift_module::default_libcall_names())
            .map_err(|e| format!("Failed to create ObjectBuilder: {}", e))?;
    let mut module = ObjectModule::new(obj_builder);

    let mut ctx = module.make_context();
    let mut fb_ctx = FunctionBuilderContext::new();

    compile_mir_program(&mut module, &mut fb_ctx, &mut ctx, program)
        .map_err(|e| format!("[AOT] {}", e))?;

    let obj_product = module.finish();
    let obj_bytes = obj_product
        .emit()
        .map_err(|e| format!("[AOT] Object emission error: {}", e))?;

    let obj_extension = if cfg!(target_os = "windows") {
        "obj"
    } else {
        "o"
    };
    let obj_path = output_path.with_extension(obj_extension);
    std::fs::write(&obj_path, &obj_bytes)
        .map_err(|e| format!("[AOT] Failed to write object file: {}", e))?;

    let shim_path = output_path.with_extension("viyal_rt.c");
    std::fs::write(&shim_path, VIYAL_RT_SHIM_C)
        .map_err(|e| format!("[AOT] Failed to write runtime shim: {}", e))?;

    let exe_path = if cfg!(target_os = "windows") {
        output_path.with_extension("exe")
    } else {
        output_path.to_path_buf()
    };

    let link_res = link_object_file(&obj_path, &shim_path, &exe_path);

    let _ = std::fs::remove_file(&obj_path);
    let _ = std::fs::remove_file(&shim_path);

    link_res?;
    println!("[AOT] Build successful: {}", exe_path.display());

    Ok(())
}

fn link_object_file(obj_path: &Path, shim_path: &Path, out_path: &Path) -> Result<(), String> {
    let candidates: Vec<&str> = if cfg!(target_os = "windows") {
        vec!["clang", "gcc", "vendor/tcc/tcc.exe", "tcc"]
    } else {
        vec!["cc", "clang", "gcc"]
    };

    let mut last_err = None;
    for cc in candidates {
        let res = Command::new(cc)
            .arg(obj_path)
            .arg(shim_path)
            .arg("-lm")
            .arg("-o")
            .arg(out_path)
            .output();
        match res {
            Ok(output) if output.status.success() => return Ok(()),
            Ok(_) => {
                // Retry without -lm (e.g., Windows clang/tcc)
                let retry = Command::new(cc)
                    .arg(obj_path)
                    .arg(shim_path)
                    .arg("-o")
                    .arg(out_path)
                    .output();
                if let Ok(out2) = retry {
                    if out2.status.success() {
                        return Ok(());
                    }
                    last_err = Some(format!(
                        "[AOT] Linker `{}` failed: {}",
                        cc,
                        String::from_utf8_lossy(&out2.stderr)
                    ));
                }
            }
            Err(_) => continue,
        }
    }

    if let Some(err) = last_err {
        Err(err)
    } else {
        Err("[AOT] Could not find a system linker (`clang`, `gcc`, `cc`, or `tcc`).".to_string())
    }
}
