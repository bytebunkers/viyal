//! JIT execution engine — used by `viyal run --jit`.

use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::FunctionBuilderContext;
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::Module;
use cranelift_native;

use mir::ir::MirProgram;

use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    static JIT_ARENA: RefCell<Vec<*mut c_char>> = const { RefCell::new(Vec::new()) };
}

fn jit_track_cstring(s: String) -> *mut c_char {
    let ptr = CString::new(s).unwrap_or_else(|_| CString::new("").unwrap()).into_raw();
    JIT_ARENA.with(|arena| arena.borrow_mut().push(ptr));
    ptr
}

extern "C" fn viyal_arena_mark() -> i64 {
    JIT_ARENA.with(|arena| arena.borrow().len() as i64)
}

extern "C" fn viyal_arena_reset(mark: i64) -> i64 {
    let target = mark.max(0) as usize;
    JIT_ARENA.with(|arena| {
        let mut vec = arena.borrow_mut();
        while vec.len() > target {
            if let Some(ptr) = vec.pop() {
                unsafe {
                    drop(CString::from_raw(ptr));
                }
            }
        }
    });
    0
}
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
    jit_track_cstring(out)
}

// ─── Collections, Encoding, Log, Channel ──────────────────────────────────────

unsafe fn alloc_i64_array(elems: &[i64]) -> i64 {
    let mut buf = Vec::with_capacity(1 + elems.len());
    buf.push(elems.len() as i64);
    buf.extend_from_slice(elems);
    let boxed = buf.into_boxed_slice();
    Box::into_raw(boxed) as *mut i64 as i64
}

unsafe fn read_i64_array(arr_ptr: i64) -> &'static [i64] {
    if arr_ptr == 0 {
        return &[];
    }
    let ptr = arr_ptr as *const i64;
    let len = unsafe { *ptr }.max(0) as usize;
    unsafe { std::slice::from_raw_parts(ptr.add(1), len) }
}

extern "C" fn viyal_collections_range(start: i64, end: i64) -> i64 {
    let elems: Vec<i64> = (start..end).collect();
    unsafe { alloc_i64_array(&elems) }
}

extern "C" fn viyal_collections_reverse(arr_ptr: i64) -> i64 {
    let mut elems = unsafe { read_i64_array(arr_ptr) }.to_vec();
    elems.reverse();
    unsafe { alloc_i64_array(&elems) }
}

extern "C" fn viyal_collections_unique(arr_ptr: i64) -> i64 {
    let src = unsafe { read_i64_array(arr_ptr) };
    let mut out = Vec::new();
    for &v in src {
        if !out.contains(&v) {
            out.push(v);
        }
    }
    unsafe { alloc_i64_array(&out) }
}

extern "C" fn viyal_collections_contains(arr_ptr: i64, target: i64) -> i8 {
    let src = unsafe { read_i64_array(arr_ptr) };
    if src.contains(&target) { 1 } else { 0 }
}

extern "C" fn viyal_collections_keys(map_ptr: i64) -> i64 {
    if map_ptr == 0 {
        return unsafe { alloc_i64_array(&[]) };
    }
    let map = unsafe { &*(map_ptr as *const HashMap<String, (i64, bool)>) };
    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort();
    let ptrs: Vec<i64> = keys
        .into_iter()
        .map(|k| CString::new(k.as_str()).unwrap().into_raw() as i64)
        .collect();
    unsafe { alloc_i64_array(&ptrs) }
}

extern "C" fn viyal_collections_has_key(map_ptr: i64, key: *const c_char) -> i8 {
    if map_ptr == 0 {
        return 0;
    }
    let map = unsafe { &*(map_ptr as *const HashMap<String, (i64, bool)>) };
    let k = unsafe { read_c_str(key) };
    if map.contains_key(&k) { 1 } else { 0 }
}

extern "C" fn viyal_encoding_hex_encode(s: *const c_char) -> *mut c_char {
    let input = unsafe { read_c_str(s) };
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.as_bytes() {
        out.push_str(&format!("{:02x}", b));
    }
    jit_track_cstring(out)
}

extern "C" fn viyal_encoding_hex_decode(s: *const c_char) -> *mut c_char {
    let input = unsafe { read_c_str(s) };
    let mut bytes = Vec::with_capacity(input.len() / 2);
    for i in (0..input.len()).step_by(2) {
        if i + 2 <= input.len() {
            if let Ok(b) = u8::from_str_radix(&input[i..i + 2], 16) {
                bytes.push(b);
            }
        }
    }
    let decoded = String::from_utf8(bytes).unwrap_or_default();
    jit_track_cstring(decoded)
}

const B64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

extern "C" fn viyal_encoding_base64_encode(s: *const c_char) -> *mut c_char {
    let input = unsafe { read_c_str(s) };
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(((bytes.len() + 2) / 3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(B64_TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            B64_TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64_TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    jit_track_cstring(out)
}

extern "C" fn viyal_encoding_base64_decode(s: *const c_char) -> *mut c_char {
    let input = unsafe { read_c_str(s) };
    let val = |b: u8| -> u32 {
        match b {
            b'A'..=b'Z' => (b - b'A') as u32,
            b'a'..=b'z' => (b - b'a' + 26) as u32,
            b'0'..=b'9' => (b - b'0' + 52) as u32,
            b'+' => 62,
            b'/' => 63,
            _ => 0,
        }
    };
    let mut out = Vec::new();
    for chunk in input.as_bytes().chunks(4) {
        if chunk.len() < 4 {
            break;
        }
        let triple = (val(chunk[0]) << 18)
            | (val(chunk[1]) << 12)
            | (val(chunk[2]) << 6)
            | val(chunk[3]);
        out.push(((triple >> 16) & 0xFF) as u8);
        if chunk[2] != b'=' {
            out.push(((triple >> 8) & 0xFF) as u8);
        }
        if chunk[3] != b'=' {
            out.push((triple & 0xFF) as u8);
        }
    }
    let decoded = String::from_utf8(out).unwrap_or_default();
    jit_track_cstring(decoded)
}

extern "C" fn viyal_encoding_fnv1a(s: *const c_char) -> i64 {
    let input = unsafe { read_c_str(s) };
    let mut h: u64 = 14695981039346656037;
    for b in input.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    h as i64
}

extern "C" fn viyal_log_info(s: *const c_char) -> i64 {
    println!("[INFO] {}", unsafe { read_c_str(s) });
    0
}
extern "C" fn viyal_log_warn(s: *const c_char) -> i64 {
    println!("[WARN] {}", unsafe { read_c_str(s) });
    0
}
extern "C" fn viyal_log_error(s: *const c_char) -> i64 {
    println!("[ERROR] {}", unsafe { read_c_str(s) });
    0
}
extern "C" fn viyal_log_debug(s: *const c_char) -> i64 {
    println!("[DEBUG] {}", unsafe { read_c_str(s) });
    0
}

extern "C" fn viyal_channel_create() -> i64 {
    let q: Box<std::collections::VecDeque<i64>> = Box::new(std::collections::VecDeque::new());
    Box::into_raw(q) as i64
}
extern "C" fn viyal_channel_send(ch_ptr: i64, val: i64) -> i64 {
    if ch_ptr == 0 {
        return 0;
    }
    let q = unsafe { &mut *(ch_ptr as *mut std::collections::VecDeque<i64>) };
    q.push_back(val);
    0
}
extern "C" fn viyal_channel_recv(ch_ptr: i64) -> i64 {
    if ch_ptr == 0 {
        return 0;
    }
    let q = unsafe { &mut *(ch_ptr as *mut std::collections::VecDeque<i64>) };
    q.pop_front().unwrap_or(0)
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
    builder.symbol("viyal_arena_mark", viyal_arena_mark as *const u8);
    builder.symbol("viyal_arena_reset", viyal_arena_reset as *const u8);
    builder.symbol("viyal_collections_range", viyal_collections_range as *const u8);
    builder.symbol("viyal_collections_reverse", viyal_collections_reverse as *const u8);
    builder.symbol("viyal_collections_unique", viyal_collections_unique as *const u8);
    builder.symbol("viyal_collections_contains", viyal_collections_contains as *const u8);
    builder.symbol("viyal_collections_keys", viyal_collections_keys as *const u8);
    builder.symbol("viyal_collections_hasKey", viyal_collections_has_key as *const u8);
    builder.symbol("viyal_encoding_hexEncode", viyal_encoding_hex_encode as *const u8);
    builder.symbol("viyal_encoding_hexDecode", viyal_encoding_hex_decode as *const u8);
    builder.symbol("viyal_encoding_base64Encode", viyal_encoding_base64_encode as *const u8);
    builder.symbol("viyal_encoding_base64Decode", viyal_encoding_base64_decode as *const u8);
    builder.symbol("viyal_encoding_fnv1a", viyal_encoding_fnv1a as *const u8);
    builder.symbol("viyal_log_info", viyal_log_info as *const u8);
    builder.symbol("viyal_log_warn", viyal_log_warn as *const u8);
    builder.symbol("viyal_log_error", viyal_log_error as *const u8);
    builder.symbol("viyal_log_debug", viyal_log_debug as *const u8);
    builder.symbol("viyal_channel_create", viyal_channel_create as *const u8);
    builder.symbol("viyal_channel_new", viyal_channel_create as *const u8);
    builder.symbol("viyal_channel_send", viyal_channel_send as *const u8);
    builder.symbol("viyal_channel_recv", viyal_channel_recv as *const u8);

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
