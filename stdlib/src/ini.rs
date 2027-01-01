use interpreter::value::Value;
use std::collections::HashMap;
use vm::object::{GcObj, MapObj};
use vm::vm::VM;

pub fn parse_env(vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 1 {
        return Err("ini.parseEnv expects 1 argument (text)".to_string());
    }
    let text = match &args[0] {
        Value::String(s) => s,
        _ => return Err("ini.parseEnv expects a string".to_string()),
    };
    let normalized = text.replace("\\n", "\n");
    let mut entries = HashMap::new();
    for raw_line in normalized.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let val = v.trim().trim_matches('"').to_string();
            entries.insert(k.trim().to_string(), Value::String(val));
        }
    }
    let h = vm.allocate(GcObj::Map(MapObj { entries }));
    Ok(Value::Object(h))
}

pub fn stringify_env(vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 1 {
        return Err("ini.stringifyEnv expects 1 argument (map)".to_string());
    }
    let entries = match &args[0] {
        Value::Object(h) => match vm.get_obj(*h) {
            Some(GcObj::Map(m)) => m.entries.clone(),
            _ => return Err("ini.stringifyEnv expects a map".to_string()),
        },
        _ => return Err("ini.stringifyEnv expects a map".to_string()),
    };
    let mut keys: Vec<String> = entries.keys().cloned().collect();
    keys.sort();
    let lines: Vec<String> = keys
        .into_iter()
        .map(|k| format!("{}={}", k, entries[&k]))
        .collect();
    Ok(Value::String(lines.join("\n")))
}
