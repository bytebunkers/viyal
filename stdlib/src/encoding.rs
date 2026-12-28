use interpreter::value::Value;
use vm::vm::VM;

const B64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn hex_encode(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 1 {
        return Err("encoding.hexEncode expects 1 argument (string)".to_string());
    }
    let s = match &args[0] {
        Value::String(s) => s,
        _ => return Err("encoding.hexEncode expects a string".to_string()),
    };
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.as_bytes() {
        out.push_str(&format!("{:02x}", b));
    }
    Ok(Value::String(out))
}

pub fn hex_decode(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 1 {
        return Err("encoding.hexDecode expects 1 argument (string)".to_string());
    }
    let s = match &args[0] {
        Value::String(s) => s,
        _ => return Err("encoding.hexDecode expects a string".to_string()),
    };
    if s.len() % 2 != 0 {
        return Err("encoding.hexDecode input length must be even".to_string());
    }
    let mut bytes = Vec::with_capacity(s.len() / 2);
    for i in (0..s.len()).step_by(2) {
        let byte = u8::from_str_radix(&s[i..i + 2], 16)
            .map_err(|_| format!("Invalid hex byte '{}'", &s[i..i + 2]))?;
        bytes.push(byte);
    }
    String::from_utf8(bytes)
        .map(Value::String)
        .map_err(|e| format!("Invalid UTF-8 in hexDecode: {}", e))
}

pub fn base64_encode(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 1 {
        return Err("encoding.base64Encode expects 1 argument (string)".to_string());
    }
    let input = match &args[0] {
        Value::String(s) => s.as_bytes(),
        _ => return Err("encoding.base64Encode expects a string".to_string()),
    };
    let mut out = String::with_capacity(((input.len() + 2) / 3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(B64_TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(B64_TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(B64_TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    Ok(Value::String(out))
}

pub fn base64_decode(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 1 {
        return Err("encoding.base64Decode expects 1 argument (string)".to_string());
    }
    let input = match &args[0] {
        Value::String(s) => s.as_bytes(),
        _ => return Err("encoding.base64Decode expects a string".to_string()),
    };
    if input.len() % 4 != 0 {
        return Err("encoding.base64Decode input length must be a multiple of 4".to_string());
    }
    let val = |b: u8| -> Result<u32, String> {
        match b {
            b'A'..=b'Z' => Ok((b - b'A') as u32),
            b'a'..=b'z' => Ok((b - b'a' + 26) as u32),
            b'0'..=b'9' => Ok((b - b'0' + 52) as u32),
            b'+' => Ok(62),
            b'/' => Ok(63),
            b'=' => Ok(0),
            _ => Err(format!("Invalid base64 character '{}'", b as char)),
        }
    };
    let mut out = Vec::with_capacity((input.len() / 4) * 3);
    for chunk in input.chunks(4) {
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        let c = val(chunk[2])?;
        let d = val(chunk[3])?;
        let triple = (a << 18) | (b << 12) | (c << 6) | d;
        out.push(((triple >> 16) & 0xFF) as u8);
        if chunk[2] != b'=' {
            out.push(((triple >> 8) & 0xFF) as u8);
        }
        if chunk[3] != b'=' {
            out.push((triple & 0xFF) as u8);
        }
    }
    String::from_utf8(out)
        .map(Value::String)
        .map_err(|e| format!("Invalid UTF-8 in base64Decode: {}", e))
}

pub fn fnv1a(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 1 {
        return Err("encoding.fnv1a expects 1 argument (string)".to_string());
    }
    let s = match &args[0] {
        Value::String(s) => s,
        _ => return Err("encoding.fnv1a expects a string".to_string()),
    };
    let mut h: u64 = 14695981039346656037;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    Ok(Value::Integer(h as i64))
}
