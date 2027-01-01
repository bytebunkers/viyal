use interpreter::value::Value;
use vm::vm::VM;

fn one_str<'a>(name: &str, args: &'a [Value]) -> Result<&'a str, String> {
    if args.len() != 1 {
        return Err(format!("validate.{} expects 1 argument", name));
    }
    match &args[0] {
        Value::String(s) => Ok(s.as_str()),
        _ => Err(format!("validate.{} expects a string", name)),
    }
}

pub fn is_email(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    let s = one_str("isEmail", args)?;
    let ok = match s.split_once('@') {
        Some((local, domain)) => {
            !local.is_empty()
                && !domain.is_empty()
                && !s.contains(' ')
                && !domain.contains('@')
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
        }
        None => false,
    };
    Ok(Value::Boolean(ok))
}

pub fn is_url(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    let s = one_str("isUrl", args)?;
    let ok = (s.starts_with("http://") || s.starts_with("https://"))
        && !s.contains(' ')
        && s.len() > 10;
    Ok(Value::Boolean(ok))
}

pub fn is_numeric(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    let s = one_str("isNumeric", args)?;
    Ok(Value::Boolean(
        !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()),
    ))
}

pub fn is_alpha(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    let s = one_str("isAlpha", args)?;
    Ok(Value::Boolean(
        !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphabetic()),
    ))
}

pub fn is_hex(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    let s = one_str("isHex", args)?;
    Ok(Value::Boolean(
        !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit()),
    ))
}

pub fn is_empty(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    let s = one_str("isEmpty", args)?;
    Ok(Value::Boolean(s.trim().is_empty()))
}
