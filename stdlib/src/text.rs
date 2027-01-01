use interpreter::value::Value;
use vm::object::{ArrayObj, GcObj};
use vm::vm::VM;

fn one_str<'a>(name: &str, args: &'a [Value]) -> Result<&'a str, String> {
    if args.len() != 1 {
        return Err(format!("text.{} expects 1 argument", name));
    }
    match &args[0] {
        Value::String(s) => Ok(s.as_str()),
        _ => Err(format!("text.{} expects a string", name)),
    }
}

pub fn lines(vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    let s = one_str("lines", args)?;
    let elements = s.lines().map(|l| Value::String(l.to_string())).collect();
    let h = vm.allocate(GcObj::Array(ArrayObj { elements }));
    Ok(Value::Object(h))
}

pub fn words(vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    let s = one_str("words", args)?;
    let elements = s
        .split_whitespace()
        .map(|w| Value::String(w.to_string()))
        .collect();
    let h = vm.allocate(GcObj::Array(ArrayObj { elements }));
    Ok(Value::Object(h))
}

pub fn capitalize(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    let s = one_str("capitalize", args)?;
    let mut chars = s.chars();
    let out = match chars.next() {
        None => String::new(),
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
    };
    Ok(Value::String(out))
}

pub fn reverse(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    let s = one_str("reverse", args)?;
    Ok(Value::String(s.chars().rev().collect()))
}

pub fn slugify(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    let s = one_str("slugify", args)?;
    let mut out = String::new();
    let mut prev_dash = false;
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    if out.ends_with('-') {
        out.pop();
    }
    Ok(Value::String(out))
}

pub fn count(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 2 {
        return Err("text.count expects 2 arguments (text, needle)".to_string());
    }
    match (&args[0], &args[1]) {
        (Value::String(s), Value::String(n)) => {
            if n.is_empty() {
                Ok(Value::Integer(0))
            } else {
                Ok(Value::Integer(s.matches(n.as_str()).count() as i64))
            }
        }
        _ => Err("text.count expects string arguments".to_string()),
    }
}

pub fn pad_left(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 3 {
        return Err("text.padLeft expects 3 arguments (str, width, ch)".to_string());
    }
    let (s, width, ch) = match (&args[0], &args[1], &args[2]) {
        (Value::String(s), Value::Integer(w), Value::String(c)) => (s, (*w).max(0) as usize, c),
        _ => return Err("text.padLeft expects (string, int, string)".to_string()),
    };
    let fill = ch.chars().next().unwrap_or(' ');
    let cur = s.chars().count();
    if cur >= width {
        return Ok(Value::String(s.clone()));
    }
    let pad: String = std::iter::repeat(fill).take(width - cur).collect();
    Ok(Value::String(format!("{}{}", pad, s)))
}

pub fn pad_right(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 3 {
        return Err("text.padRight expects 3 arguments (str, width, ch)".to_string());
    }
    let (s, width, ch) = match (&args[0], &args[1], &args[2]) {
        (Value::String(s), Value::Integer(w), Value::String(c)) => (s, (*w).max(0) as usize, c),
        _ => return Err("text.padRight expects (string, int, string)".to_string()),
    };
    let fill = ch.chars().next().unwrap_or(' ');
    let cur = s.chars().count();
    if cur >= width {
        return Ok(Value::String(s.clone()));
    }
    let pad: String = std::iter::repeat(fill).take(width - cur).collect();
    Ok(Value::String(format!("{}{}", s, pad)))
}
