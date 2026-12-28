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

typedef struct ViyalAllocNode {
    struct ViyalAllocNode* next;
    unsigned char data[];
} ViyalAllocNode;

static ViyalAllocNode* viyal_alloc_head = NULL;
static int viyal_atexit_registered = 0;

static void viyal_arena_free_all(void) {
    ViyalAllocNode* cur = viyal_alloc_head;
    while (cur) {
        ViyalAllocNode* next = cur->next;
        free(cur);
        cur = next;
    }
    viyal_alloc_head = NULL;
}

static void* viyal_arena_alloc(size_t size) {
    if (!viyal_atexit_registered) {
        atexit(viyal_arena_free_all);
        viyal_atexit_registered = 1;
    }
    ViyalAllocNode* node = (ViyalAllocNode*)malloc(sizeof(ViyalAllocNode) + size);
    if (!node) {
        fprintf(stderr, "viyal runtime: out of memory (%zu bytes)\n", size);
        exit(1);
    }
    node->next = viyal_alloc_head;
    viyal_alloc_head = node;
    return node->data;
}

static ViyalAllocNode* viyal_arena_mark(void) {
    return viyal_alloc_head;
}

static void viyal_arena_reset(ViyalAllocNode* mark) {
    while (viyal_alloc_head && viyal_alloc_head != mark) {
        ViyalAllocNode* next = viyal_alloc_head->next;
        free(viyal_alloc_head);
        viyal_alloc_head = next;
    }
}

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
    char* out = (char*)viyal_arena_alloc(la + lb + 1);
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
    char* buf = (char*)viyal_arena_alloc((size_t)len + 1);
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
    uint8_t* tags;
} ViyalMap;

static uint64_t viyal_hash_str(const char* s) {
    uint64_t h = 14695981039346656037ULL;
    while (*s) {
        h ^= (unsigned char)(*s++);
        h *= 1099511628211ULL;
    }
    return h;
}

static void viyal_map_grow(ViyalMap* m) {
    int64_t old_cap = m->cap;
    char** old_keys = m->keys;
    int64_t* old_vals = m->vals;
    uint8_t* old_tags = m->tags;
    m->cap = old_cap * 2;
    m->keys = (char**)calloc((size_t)m->cap, sizeof(char*));
    m->vals = (int64_t*)calloc((size_t)m->cap, sizeof(int64_t));
    m->tags = (uint8_t*)calloc((size_t)m->cap, sizeof(uint8_t));
    uint64_t mask = (uint64_t)(m->cap - 1);
    for (int64_t i = 0; i < old_cap; i++) {
        if (old_keys[i]) {
            uint64_t idx = viyal_hash_str(old_keys[i]) & mask;
            while (m->keys[idx]) {
                idx = (idx + 1) & mask;
            }
            m->keys[idx] = old_keys[i];
            m->vals[idx] = old_vals[i];
            m->tags[idx] = old_tags[i];
        }
    }
    free(old_keys);
    free(old_vals);
    free(old_tags);
}

int64_t viyal_map_new(int64_t cap) {
    ViyalMap* m = (ViyalMap*)malloc(sizeof(ViyalMap));
    int64_t real_cap = 8;
    while (real_cap < cap * 2) real_cap *= 2;
    m->len = 0;
    m->cap = real_cap;
    m->keys = (char**)calloc((size_t)m->cap, sizeof(char*));
    m->vals = (int64_t*)calloc((size_t)m->cap, sizeof(int64_t));
    m->tags = (uint8_t*)calloc((size_t)m->cap, sizeof(uint8_t));
    return (int64_t)(uintptr_t)m;
}

static int64_t viyal_map_set_tagged(int64_t ptr, const char* key, int64_t val, uint8_t tag) {
    ViyalMap* m = (ViyalMap*)(uintptr_t)ptr;
    if (!m || !key) return 0;
    if ((m->len + 1) * 10 >= m->cap * 7) {
        viyal_map_grow(m);
    }
    uint64_t mask = (uint64_t)(m->cap - 1);
    uint64_t idx = viyal_hash_str(key) & mask;
    while (m->keys[idx]) {
        if (strcmp(m->keys[idx], key) == 0) {
            m->vals[idx] = val;
            m->tags[idx] = tag;
            return val;
        }
        idx = (idx + 1) & mask;
    }
    m->keys[idx] = viyal_str_concat(key, "");
    m->vals[idx] = val;
    m->tags[idx] = tag;
    m->len++;
    return val;
}

int64_t viyal_map_set(int64_t ptr, const char* key, int64_t val) {
    return viyal_map_set_tagged(ptr, key, val, 0);
}

int64_t viyal_map_set_str(int64_t ptr, const char* key, int64_t val) {
    return viyal_map_set_tagged(ptr, key, val, 1);
}

int64_t viyal_map_get(int64_t ptr, const char* key) {
    ViyalMap* m = (ViyalMap*)(uintptr_t)ptr;
    if (!m || !key) return 0;
    uint64_t mask = (uint64_t)(m->cap - 1);
    uint64_t idx = viyal_hash_str(key) & mask;
    while (m->keys[idx]) {
        if (strcmp(m->keys[idx], key) == 0) {
            return m->vals[idx];
        }
        idx = (idx + 1) & mask;
    }
    return 0;
}

char* viyal_json_stringify(int64_t ptr) {
    ViyalMap* m = (ViyalMap*)(uintptr_t)ptr;
    if (!m) {
        return viyal_str_concat("{}", "");
    }
    size_t cap = 64;
    size_t len = 0;
    char* buf = (char*)malloc(cap);
    buf[len++] = '{';
    int first = 1;
    for (int64_t i = 0; i < m->cap; i++) {
        if (!m->keys[i]) continue;
        char val_buf[64];
        const char* val_str = "";
        int is_str = m->tags[i] == 1;
        if (is_str) {
            val_str = m->vals[i] ? (const char*)(uintptr_t)m->vals[i] : "";
        } else {
            snprintf(val_buf, sizeof(val_buf), "%lld", (long long)m->vals[i]);
            val_str = val_buf;
        }
        size_t need = strlen(m->keys[i]) + strlen(val_str) + 12;
        if (len + need >= cap) {
            while (len + need >= cap) cap *= 2;
            buf = (char*)realloc(buf, cap);
        }
        if (!first) buf[len++] = ',';
        first = 0;
        buf[len++] = '"';
        memcpy(buf + len, m->keys[i], strlen(m->keys[i]));
        len += strlen(m->keys[i]);
        buf[len++] = '"';
        buf[len++] = ':';
        if (is_str) buf[len++] = '"';
        memcpy(buf + len, val_str, strlen(val_str));
        len += strlen(val_str);
        if (is_str) buf[len++] = '"';
    }
    buf[len++] = '}';
    buf[len] = '\0';
    char* managed = (char*)viyal_arena_alloc(len + 1);
    memcpy(managed, buf, len + 1);
    free(buf);
    return managed;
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
