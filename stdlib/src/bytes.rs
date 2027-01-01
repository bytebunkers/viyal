use interpreter::value::Value;
use vm::object::{ArrayObj, GcObj};
use vm::vm::VM;

pub fn from_string(vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 1 {
        return Err("bytes.fromString expects 1 argument (string)".to_string());
    }
    let s = match &args[0] {
        Value::String(s) => s,
        _ => return Err("bytes.fromString expects a string".to_string()),
    };
    let elements = s.bytes().map(|b| Value::Integer(b as i64)).collect();
    let h = vm.allocate(GcObj::Array(ArrayObj { elements }));
    Ok(Value::Object(h))
}

pub fn to_string(vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 1 {
        return Err("bytes.toString expects 1 argument (byte array)".to_string());
    }
    let elements = match &args[0] {
        Value::Object(h) => match vm.get_obj(*h) {
            Some(GcObj::Array(arr)) => &arr.elements,
            _ => return Err("bytes.toString expects an array".to_string()),
        },
        _ => return Err("bytes.toString expects an array".to_string()),
    };
    let mut raw = Vec::with_capacity(elements.len());
    for el in elements {
        match el {
            Value::Integer(b) => raw.push((*b & 0xFF) as u8),
            _ => return Err("bytes.toString expects integer byte elements".to_string()),
        }
    }
    String::from_utf8(raw)
        .map(Value::String)
        .map_err(|e| format!("Invalid UTF-8 in bytes.toString: {}", e))
}

pub fn xor(vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 2 {
        return Err("bytes.xor expects 2 arguments (bytes, key)".to_string());
    }
    let key = match &args[1] {
        Value::Integer(k) => (*k & 0xFF) as u8,
        _ => return Err("bytes.xor expects an integer key".to_string()),
    };
    let elements = match &args[0] {
        Value::Object(h) => match vm.get_obj(*h) {
            Some(GcObj::Array(arr)) => arr.elements.clone(),
            _ => return Err("bytes.xor expects an array".to_string()),
        },
        _ => return Err("bytes.xor expects an array".to_string()),
    };
    let mut out = Vec::with_capacity(elements.len());
    for el in elements {
        match el {
            Value::Integer(b) => out.push(Value::Integer((((b & 0xFF) as u8) ^ key) as i64)),
            _ => return Err("bytes.xor expects integer byte elements".to_string()),
        }
    }
    let h = vm.allocate(GcObj::Array(ArrayObj { elements: out }));
    Ok(Value::Object(h))
}
