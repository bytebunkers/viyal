use interpreter::value::Value;
use vm::object::{ArrayObj, GcObj};
use vm::vm::VM;

pub fn parse_line(vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 1 {
        return Err("csv.parseLine expects 1 argument (line)".to_string());
    }
    let line = match &args[0] {
        Value::String(s) => s,
        _ => return Err("csv.parseLine expects a string".to_string()),
    };
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                if in_quotes && chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    in_quotes = !in_quotes;
                }
            }
            ',' if !in_quotes => {
                fields.push(Value::String(cur.trim().to_string()));
                cur.clear();
            }
            _ => cur.push(c),
        }
    }
    fields.push(Value::String(cur.trim().to_string()));
    let handle = vm.allocate(GcObj::Array(ArrayObj { elements: fields }));
    Ok(Value::Object(handle))
}

pub fn stringify_row(vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 1 {
        return Err("csv.stringifyRow expects 1 argument (array)".to_string());
    }
    let elements = match &args[0] {
        Value::Object(h) => match vm.get_obj(*h) {
            Some(GcObj::Array(arr)) => arr.elements.clone(),
            _ => return Err("csv.stringifyRow expects an array".to_string()),
        },
        _ => return Err("csv.stringifyRow expects an array".to_string()),
    };
    let parts: Vec<String> = elements
        .into_iter()
        .map(|v| {
            let s = format!("{}", v);
            if s.contains(',') || s.contains('"') || s.contains('\n') {
                format!("\"{}\"", s.replace('"', "\"\""))
            } else {
                s
            }
        })
        .collect();
    Ok(Value::String(parts.join(",")))
}
