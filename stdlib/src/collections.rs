use interpreter::value::Value;
use vm::object::{ArrayObj, GcObj};
use vm::vm::VM;

pub fn range(vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 2 {
        return Err("collections.range expects 2 arguments (start, end)".to_string());
    }
    let (start, end) = match (&args[0], &args[1]) {
        (Value::Integer(s), Value::Integer(e)) => (*s, *e),
        _ => return Err("collections.range expects integer arguments".to_string()),
    };
    let elements = (start..end).map(Value::Integer).collect();
    let handle = vm.allocate(GcObj::Array(ArrayObj { elements }));
    Ok(Value::Object(handle))
}

pub fn reverse(vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 1 {
        return Err("collections.reverse expects 1 argument (array)".to_string());
    }
    let mut elements = match &args[0] {
        Value::Object(h) => match vm.get_obj(*h) {
            Some(GcObj::Array(arr)) => arr.elements.clone(),
            _ => return Err("collections.reverse expects an array".to_string()),
        },
        _ => return Err("collections.reverse expects an array".to_string()),
    };
    elements.reverse();
    let handle = vm.allocate(GcObj::Array(ArrayObj { elements }));
    Ok(Value::Object(handle))
}

pub fn contains(vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 2 {
        return Err("collections.contains expects 2 arguments (array, value)".to_string());
    }
    let elements = match &args[0] {
        Value::Object(h) => match vm.get_obj(*h) {
            Some(GcObj::Array(arr)) => &arr.elements,
            _ => return Err("collections.contains expects an array".to_string()),
        },
        _ => return Err("collections.contains expects an array".to_string()),
    };
    Ok(Value::Boolean(elements.iter().any(|v| v == &args[1])))
}

pub fn unique(vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 1 {
        return Err("collections.unique expects 1 argument (array)".to_string());
    }
    let src = match &args[0] {
        Value::Object(h) => match vm.get_obj(*h) {
            Some(GcObj::Array(arr)) => arr.elements.clone(),
            _ => return Err("collections.unique expects an array".to_string()),
        },
        _ => return Err("collections.unique expects an array".to_string()),
    };
    let mut out: Vec<Value> = Vec::new();
    for item in src {
        if !out.iter().any(|v| v == &item) {
            out.push(item);
        }
    }
    let handle = vm.allocate(GcObj::Array(ArrayObj { elements: out }));
    Ok(Value::Object(handle))
}

pub fn keys(vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 1 {
        return Err("collections.keys expects 1 argument (map)".to_string());
    }
    let mut key_list: Vec<String> = match &args[0] {
        Value::Object(h) => match vm.get_obj(*h) {
            Some(GcObj::Map(m)) => m.entries.keys().cloned().collect(),
            _ => return Err("collections.keys expects a map".to_string()),
        },
        _ => return Err("collections.keys expects a map".to_string()),
    };
    key_list.sort();
    let elements = key_list.into_iter().map(Value::String).collect();
    let handle = vm.allocate(GcObj::Array(ArrayObj { elements }));
    Ok(Value::Object(handle))
}

pub fn values(vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 1 {
        return Err("collections.values expects 1 argument (map)".to_string());
    }
    let entries = match &args[0] {
        Value::Object(h) => match vm.get_obj(*h) {
            Some(GcObj::Map(m)) => m.entries.clone(),
            _ => return Err("collections.values expects a map".to_string()),
        },
        _ => return Err("collections.values expects a map".to_string()),
    };
    let mut key_list: Vec<String> = entries.keys().cloned().collect();
    key_list.sort();
    let elements = key_list
        .into_iter()
        .filter_map(|k| entries.get(&k).cloned())
        .collect();
    let handle = vm.allocate(GcObj::Array(ArrayObj { elements }));
    Ok(Value::Object(handle))
}

pub fn has_key(vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 2 {
        return Err("collections.hasKey expects 2 arguments (map, key)".to_string());
    }
    let key = match &args[1] {
        Value::String(s) => s,
        _ => return Err("collections.hasKey expects a string key".to_string()),
    };
    let found = match &args[0] {
        Value::Object(h) => match vm.get_obj(*h) {
            Some(GcObj::Map(m)) => m.entries.contains_key(key),
            _ => return Err("collections.hasKey expects a map".to_string()),
        },
        _ => return Err("collections.hasKey expects a map".to_string()),
    };
    Ok(Value::Boolean(found))
}
