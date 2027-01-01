use interpreter::value::Value;
use vm::object::GcObj;
use vm::vm::VM;

fn read_nums(name: &str, vm: &VM, args: &[Value]) -> Result<Vec<f64>, String> {
    if args.len() != 1 {
        return Err(format!("stats.{} expects 1 argument (array)", name));
    }
    let elements = match &args[0] {
        Value::Object(h) => match vm.get_obj(*h) {
            Some(GcObj::Array(arr)) => &arr.elements,
            _ => return Err(format!("stats.{} expects an array", name)),
        },
        _ => return Err(format!("stats.{} expects an array", name)),
    };
    let mut nums = Vec::with_capacity(elements.len());
    for el in elements {
        match el {
            Value::Integer(i) => nums.push(*i as f64),
            Value::Float(f) => nums.push(*f),
            _ => return Err(format!("stats.{} expects numeric array elements", name)),
        }
    }
    Ok(nums)
}

pub fn sum(vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    let nums = read_nums("sum", vm, args)?;
    Ok(Value::Float(nums.iter().sum()))
}

pub fn mean(vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    let nums = read_nums("mean", vm, args)?;
    if nums.is_empty() {
        return Ok(Value::Float(0.0));
    }
    Ok(Value::Float(nums.iter().sum::<f64>() / nums.len() as f64))
}

pub fn min(vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    let nums = read_nums("min", vm, args)?;
    if nums.is_empty() {
        return Err("stats.min on empty array".to_string());
    }
    Ok(Value::Float(nums.into_iter().fold(f64::INFINITY, f64::min)))
}

pub fn max(vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    let nums = read_nums("max", vm, args)?;
    if nums.is_empty() {
        return Err("stats.max on empty array".to_string());
    }
    Ok(Value::Float(
        nums.into_iter().fold(f64::NEG_INFINITY, f64::max),
    ))
}

pub fn median(vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    let mut nums = read_nums("median", vm, args)?;
    if nums.is_empty() {
        return Ok(Value::Float(0.0));
    }
    nums.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mid = nums.len() / 2;
    let res = if nums.len() % 2 == 1 {
        nums[mid]
    } else {
        (nums[mid - 1] + nums[mid]) / 2.0
    };
    Ok(Value::Float(res))
}

pub fn variance(vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    let nums = read_nums("variance", vm, args)?;
    if nums.is_empty() {
        return Ok(Value::Float(0.0));
    }
    let avg = nums.iter().sum::<f64>() / nums.len() as f64;
    let var = nums.iter().map(|x| (x - avg) * (x - avg)).sum::<f64>() / nums.len() as f64;
    Ok(Value::Float(var))
}
