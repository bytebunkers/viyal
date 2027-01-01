use interpreter::value::Value;
use vm::vm::VM;

pub fn encode(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 1 {
        return Err("url.encode expects 1 argument (string)".to_string());
    }
    let s = match &args[0] {
        Value::String(s) => s,
        _ => return Err("url.encode expects a string".to_string()),
    };
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    Ok(Value::String(out))
}

pub fn decode(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 1 {
        return Err("url.decode expects 1 argument (string)".to_string());
    }
    let s = match &args[0] {
        Value::String(s) => s.as_bytes(),
        _ => return Err("url.decode expects a string".to_string()),
    };
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        match s[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < s.len() => {
                let hex = std::str::from_utf8(&s[i + 1..i + 3])
                    .map_err(|_| "Invalid percent-encoding".to_string())?;
                let byte = u8::from_str_radix(hex, 16)
                    .map_err(|_| format!("Invalid percent-encoding '%{}'", hex))?;
                out.push(byte);
                i += 3;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out)
        .map(Value::String)
        .map_err(|e| format!("Invalid UTF-8 in url.decode: {}", e))
}
