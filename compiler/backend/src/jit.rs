//! JIT execution engine — used by `viyal run --jit`.

use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::FunctionBuilderContext;
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::Module;
use cranelift_native;

use mir::ir::MirProgram;

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::translator::compile_mir_program;

unsafe fn read_c_str(ptr: *const c_char) -> String {
    if ptr.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned()
    }
}

fn leak_c_str(s: &str) -> *mut c_char {
    CString::new(s).unwrap_or_default().into_raw()
}

extern "C" fn print_i64(val: i64) -> i64 {
    println!("{}", val);
    0
}
extern "C" fn print_f64(val: f64) -> i64 {
    println!("{}", val);
    0
}
extern "C" fn print_bool(val: i8) -> i64 {
    println!("{}", val != 0);
    0
}
extern "C" fn print_str(ptr: *const c_char) -> i64 {
    if ptr.is_null() {
        println!("null");
    } else {
        println!("{}", unsafe { read_c_str(ptr) });
    }
    0
}
extern "C" fn viyal_str_concat(a: *const c_char, b: *const c_char) -> *mut c_char {
    let sa = unsafe { read_c_str(a) };
    let sb = unsafe { read_c_str(b) };
    leak_c_str(&format!("{}{}", sa, sb))
}
extern "C" fn viyal_str_eq(a: *const c_char, b: *const c_char) -> i8 {
    let sa = unsafe { read_c_str(a) };
    let sb = unsafe { read_c_str(b) };
    if sa == sb { 1 } else { 0 }
}
extern "C" fn viyal_str_len(s: *const c_char) -> i64 {
    unsafe { read_c_str(s) }.chars().count() as i64
}
extern "C" fn viyal_str_contains(s: *const c_char, sub: *const c_char) -> i8 {
    let ss = unsafe { read_c_str(s) };
    let ssub = unsafe { read_c_str(sub) };
    if ss.contains(&ssub) { 1 } else { 0 }
}
extern "C" fn viyal_math_abs(x: i64) -> i64 {
    x.abs()
}
extern "C" fn viyal_math_min(a: i64, b: i64) -> i64 {
    a.min(b)
}
extern "C" fn viyal_math_max(a: i64, b: i64) -> i64 {
    a.max(b)
}
extern "C" fn viyal_math_sqrt(x: f64) -> f64 {
    x.sqrt()
}
extern "C" fn viyal_math_pow(a: f64, b: f64) -> f64 {
    a.powf(b)
}
extern "C" fn viyal_math_floor(x: f64) -> f64 {
    x.floor()
}
extern "C" fn viyal_math_ceil(x: f64) -> f64 {
    x.ceil()
}
extern "C" fn viyal_fs_exists(path: *const c_char) -> i8 {
    let p = unsafe { read_c_str(path) };
    if std::path::Path::new(&p).exists() { 1 } else { 0 }
}
extern "C" fn viyal_fs_write_text(path: *const c_char, content: *const c_char) -> i64 {
    let p = unsafe { read_c_str(path) };
    let c = unsafe { read_c_str(content) };
    if std::fs::write(p, c).is_ok() { 0 } else { -1 }
}
extern "C" fn viyal_fs_read_text(path: *const c_char) -> *mut c_char {
    let p = unsafe { read_c_str(path) };
    let content = std::fs::read_to_string(p).unwrap_or_default();
    leak_c_str(&content)
}
extern "C" fn viyal_time_now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
extern "C" fn viyal_os_exit(code: i64) -> i64 {
    std::process::exit(code as i32)
}
extern "C" fn viyal_map_new(_cap: i64) -> i64 {
    let map: Box<HashMap<String, (i64, bool)>> = Box::new(HashMap::new());
    Box::into_raw(map) as i64
}
extern "C" fn viyal_map_set(map_ptr: i64, key: *const c_char, val: i64) -> i64 {
    if map_ptr == 0 {
        return 0;
    }
    let map = unsafe { &mut *(map_ptr as *mut HashMap<String, (i64, bool)>) };
    let k = unsafe { read_c_str(key) };
    map.insert(k, (val, false));
    val
}
extern "C" fn viyal_map_set_str(map_ptr: i64, key: *const c_char, val: i64) -> i64 {
    if map_ptr == 0 {
        return 0;
    }
    let map = unsafe { &mut *(map_ptr as *mut HashMap<String, (i64, bool)>) };
    let k = unsafe { read_c_str(key) };
    map.insert(k, (val, true));
    val
}
extern "C" fn viyal_map_get(map_ptr: i64, key: *const c_char) -> i64 {
    if map_ptr == 0 {
        return 0;
    }
    let map = unsafe { &*(map_ptr as *const HashMap<String, (i64, bool)>) };
    let k = unsafe { read_c_str(key) };
    map.get(&k).map(|(v, _)| *v).unwrap_or(0)
}
extern "C" fn viyal_json_stringify(map_ptr: i64) -> *mut c_char {
    if map_ptr == 0 {
        return CString::new("{}").unwrap().into_raw();
    }
    let map = unsafe { &*(map_ptr as *const HashMap<String, (i64, bool)>) };
    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort();
    let mut out = String::from("{");
    for (i, k) in keys.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let escaped_k = k.replace('\\', "\\\\").replace('"', "\\\"");
        out.push('"');
        out.push_str(&escaped_k);
        out.push_str("\":");
        let (v, is_str) = map[*k];
        if is_str {
            let s = unsafe { read_c_str(v as *const c_char) };
            let escaped_v = s.replace('\\', "\\\\").replace('"', "\\\"");
            out.push('"');
            out.push_str(&escaped_v);
            out.push('"');
        } else {
            out.push_str(&v.to_string());
        }
    }
    out.push('}');
    CString::new(out).unwrap().into_raw()
}

pub fn execute_jit(program: &MirProgram) -> Result<i64, String> {
    let mut flag_builder = settings::builder();
    flag_builder.set("opt_level", "speed").unwrap();
    let isa_builder = cranelift_native::builder()
        .map_err(|e| format!("Failed to detect host ISA for JIT: {}", e))?;
    let isa = isa_builder
        .finish(settings::Flags::new(flag_builder))
        .map_err(|e| format!("Failed to build ISA: {}", e))?;

    let mut builder = JITBuilder::with_isa(isa, cranelift_module::default_libcall_names());

    builder.symbol("print", print_i64 as *const u8);
    builder.symbol("print_f64", print_f64 as *const u8);
    builder.symbol("print_bool", print_bool as *const u8);
    builder.symbol("print_str", print_str as *const u8);
    builder.symbol("viyal_str_concat", viyal_str_concat as *const u8);
    builder.symbol("viyal_str_eq", viyal_str_eq as *const u8);
    builder.symbol("viyal_str_len", viyal_str_len as *const u8);
    builder.symbol("viyal_str_contains", viyal_str_contains as *const u8);
    builder.symbol("viyal_math_abs", viyal_math_abs as *const u8);
    builder.symbol("viyal_math_min", viyal_math_min as *const u8);
    builder.symbol("viyal_math_max", viyal_math_max as *const u8);
    builder.symbol("viyal_math_sqrt", viyal_math_sqrt as *const u8);
    builder.symbol("viyal_math_pow", viyal_math_pow as *const u8);
    builder.symbol("viyal_math_floor", viyal_math_floor as *const u8);
    builder.symbol("viyal_math_ceil", viyal_math_ceil as *const u8);
    builder.symbol("viyal_fs_exists", viyal_fs_exists as *const u8);
    builder.symbol("viyal_fs_writeText", viyal_fs_write_text as *const u8);
    builder.symbol("viyal_fs_readText", viyal_fs_read_text as *const u8);
    builder.symbol("viyal_time_nowMillis", viyal_time_now_millis as *const u8);
    builder.symbol("viyal_os_exit", viyal_os_exit as *const u8);
    builder.symbol("viyal_map_new", viyal_map_new as *const u8);
    builder.symbol("viyal_map_set", viyal_map_set as *const u8);
    builder.symbol("viyal_map_set_str", viyal_map_set_str as *const u8);
    builder.symbol("viyal_map_get", viyal_map_get as *const u8);
    builder.symbol("viyal_json_stringify", viyal_json_stringify as *const u8);

    let mut module = JITModule::new(builder);
    let mut ctx = module.make_context();
    let mut fb_ctx = FunctionBuilderContext::new();

    compile_mir_program(&mut module, &mut fb_ctx, &mut ctx, program)
        .map_err(|e| format!("[JIT] {}", e))?;

    module
        .finalize_definitions()
        .map_err(|e| format!("[JIT] Finalize error: {}", e))?;

    let _ = program
        .functions
        .get("main")
        .ok_or_else(|| "[JIT] No `main` function found in MIR program".to_string())?;

    let func_id = module
        .get_name("main")
        .ok_or_else(|| "[JIT] `main` was not exported from the JIT module".to_string())?;

    let func_id = match func_id {
        cranelift_module::FuncOrDataId::Func(id) => id,
        _ => return Err("[JIT] `main` is not a function".to_string()),
    };

    let raw_fn_ptr = module.get_finalized_function(func_id);
    let main_fn: unsafe extern "C" fn() -> i64 = unsafe { std::mem::transmute(raw_fn_ptr) };
    let result = unsafe { main_fn() };

    Ok(result)
}
