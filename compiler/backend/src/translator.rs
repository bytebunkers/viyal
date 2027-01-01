//! MIR → Cranelift IR translator.
//!
//! Shared by both `JITModule` (`viyal run --jit`) and `ObjectModule` (`viyal build --release`).

use cranelift_codegen::Context;
use cranelift_codegen::ir::{
    AbiParam, Block, Function, InstBuilder, MemFlags, TrapCode, UserFuncName, Value,
    condcodes::{FloatCC, IntCC},
    types,
};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_module::{DataDescription, DataId, FuncId, Linkage, Module};

use ast::{BinaryOp, Literal, Type};
use mir::ir::{MirFunction, MirProgram, Operand, Rvalue, Statement, Terminator};

use std::collections::{HashMap, HashSet};

// ─── Type Mapping ────────────────────────────────────────────────────────────

/// Map a Viyal `ast::Type` to a Cranelift scalar type.
pub fn viyal_type_to_cl(ty: &Option<Type>) -> Option<types::Type> {
    match ty {
        Some(Type::Named(n, _)) => match n.as_str() {
            "void" | "Void" => None,
            "int" | "Int" => Some(types::I64),
            "double" | "float" | "Float" | "Double" => Some(types::F64),
            "bool" | "Bool" => Some(types::I8),
            _ => Some(types::I64),
        },
        _ => Some(types::I64),
    }
}

fn is_string_type(ty: &Type) -> bool {
    matches!(ty, Type::Named(n, _) if n == "String" || n == "string")
}

fn is_scalar_return(ty: &Option<Type>) -> bool {
    match ty {
        None => true,
        Some(Type::Named(n, args)) if args.is_empty() => matches!(
            n.as_str(),
            "void" | "Void" | "int" | "Int" | "float" | "double" | "Float" | "Double" | "bool" | "Bool"
        ),
        _ => false,
    }
}

fn can_reset_arena_on_return(mir_fn: &MirFunction) -> bool {
    if !is_scalar_return(&mir_fn.return_type) {
        return false;
    }
    let mut has_alloc = false;
    for bb in &mir_fn.basic_blocks {
        for stmt in &bb.statements {
            let Statement::Assign(_, rvalue) = stmt;
            match rvalue {
                Rvalue::PropertyAssign(..)
                | Rvalue::IndexAssign(..)
                | Rvalue::Closure(..) => return false,
                Rvalue::Call {
                    func: Operand::Constant(Literal::String(name)),
                    ..
                } => {
                    if name == "viyal_channel_send" {
                        return false;
                    }
                    if matches!(
                        name.as_str(),
                        "viyal_str_concat"
                            | "viyal_json_stringify"
                            | "viyal_fs_readText"
                            | "viyal_encoding_hexEncode"
                            | "viyal_encoding_hexDecode"
                            | "viyal_encoding_base64Encode"
                            | "viyal_encoding_base64Decode"
                            | "viyal_collections_range"
                            | "viyal_collections_reverse"
                            | "viyal_collections_unique"
                            | "viyal_collections_keys"
                    ) {
                        has_alloc = true;
                    }
                }
                _ => {}
            }
        }
    }
    has_alloc
}

// ─── FunctionTranslator ───────────────────────────────────────────────────────

pub struct FunctionTranslator<'a> {
    pub builder: FunctionBuilder<'a>,
    vars: HashMap<usize, (Variable, types::Type)>,
    blocks: HashMap<usize, Block>,
    func_refs: HashMap<String, cranelift_codegen::ir::FuncRef>,
    data_refs: HashMap<String, cranelift_codegen::ir::GlobalValue>,
    pub mir_program: &'a MirProgram,
    pub unsupported_calls: Vec<String>,
    arena_mark: Option<Value>,
}

impl<'a> FunctionTranslator<'a> {
    pub fn new(
        builder: FunctionBuilder<'a>,
        func_refs: HashMap<String, cranelift_codegen::ir::FuncRef>,
        data_refs: HashMap<String, cranelift_codegen::ir::GlobalValue>,
        mir_program: &'a MirProgram,
    ) -> Self {
        Self {
            builder,
            vars: HashMap::new(),
            blocks: HashMap::new(),
            func_refs,
            data_refs,
            mir_program,
            unsupported_calls: Vec::new(),
            arena_mark: None,
        }
    }

    fn coerce_val(&mut self, val: Value, target_ty: types::Type) -> Value {
        let cur_ty = self.builder.func.dfg.value_type(val);
        if cur_ty == target_ty {
            return val;
        }
        match (cur_ty, target_ty) {
            (types::I8, types::I64) => self.builder.ins().uextend(types::I64, val),
            (types::I64, types::I8) => self.builder.ins().ireduce(types::I8, val),
            (types::I64, types::F64) => self.builder.ins().fcvt_from_sint(types::F64, val),
            (types::F64, types::I64) => self.builder.ins().fcvt_to_sint(types::I64, val),
            _ => val,
        }
    }

    fn operand_ast_type(&self, operand: &Operand, mir_fn: &MirFunction) -> Option<Type> {
        match operand {
            Operand::Constant(lit) => match lit {
                Literal::Integer(_) => Some(Type::Named("int".to_string(), Vec::new())),
                Literal::Float(_) => Some(Type::Named("double".to_string(), Vec::new())),
                Literal::Boolean(_) => Some(Type::Named("bool".to_string(), Vec::new())),
                Literal::String(_) => Some(Type::Named("String".to_string(), Vec::new())),
                Literal::Null => None,
            },
            Operand::Copy(local) => mir_fn.locals.get(local.0).map(|d| d.ty.clone()),
        }
    }

    pub fn translate(mut self, mir_fn: &MirFunction) -> Vec<String> {
        // 1. Declare a Cranelift Variable for every MIR local.
        for (idx, local_decl) in mir_fn.locals.iter().enumerate() {
            let var = Variable::from_u32(idx as u32);
            let cl_type = viyal_type_to_cl(&Some(local_decl.ty.clone())).unwrap_or(types::I64);
            self.builder.declare_var(var, cl_type);
            self.vars.insert(idx, (var, cl_type));
        }

        // 2. Pre-create a Cranelift Block for every MIR basic block.
        for bb in &mir_fn.basic_blocks {
            let block = self.builder.create_block();
            self.blocks.insert(bb.id, block);
        }

        // 3. Append function parameters to the entry block.
        let entry_block = *self
            .blocks
            .get(&0)
            .expect("MIR function has no entry block");
        self.builder
            .append_block_params_for_function_params(entry_block);
        self.builder.switch_to_block(entry_block);

        for (param_idx, &local) in mir_fn.params.iter().enumerate() {
            let val = self.builder.block_params(entry_block)[param_idx];
            if let Some(&(var, _)) = self.vars.get(&local.0) {
                self.builder.def_var(var, val);
            }
        }

        // Capture arena mark on entry for non-escaping allocating functions.
        if can_reset_arena_on_return(mir_fn) {
            if let Some(&mark_ref) = self.func_refs.get("viyal_arena_mark") {
                let call = self.builder.ins().call(mark_ref, &[]);
                self.arena_mark = Some(self.builder.inst_results(call)[0]);
            }
        }

        // 4. Translate each basic block.
        let bbs = mir_fn.basic_blocks.clone();
        for bb in &bbs {
            let cl_block = *self.blocks.get(&bb.id).expect("Block not pre-created");
            if bb.id != 0 {
                self.builder.switch_to_block(cl_block);
            }
            for stmt in &bb.statements {
                self.translate_stmt(stmt, mir_fn);
            }
            self.translate_terminator(&bb.terminator, mir_fn);
        }

        self.builder.seal_all_blocks();
        self.builder.finalize();
        self.unsupported_calls
    }

    fn translate_stmt(&mut self, stmt: &Statement, mir_fn: &MirFunction) {
        match stmt {
            Statement::Assign(local, rvalue) => {
                let raw_val = self.translate_rvalue(rvalue, mir_fn);
                if let Some(&(var, target_ty)) = self.vars.get(&local.0) {
                    let coerced = self.coerce_val(raw_val, target_ty);
                    self.builder.def_var(var, coerced);
                }
            }
        }
    }

    fn translate_rvalue(&mut self, rvalue: &Rvalue, mir_fn: &MirFunction) -> Value {
        match rvalue {
            Rvalue::Use(operand) => self.translate_operand(operand),

            Rvalue::BinaryOp(op, lhs, rhs) => {
                let l_raw = self.translate_operand(lhs);
                let r_raw = self.translate_operand(rhs);
                let l_ast = self.operand_ast_type(lhs, mir_fn);
                let r_ast = self.operand_ast_type(rhs, mir_fn);
                let is_str = l_ast.as_ref().is_some_and(is_string_type)
                    || r_ast.as_ref().is_some_and(is_string_type);

                if is_str && matches!(op, BinaryOp::Add | BinaryOp::Eq | BinaryOp::NotEq) {
                    let l_ptr = self.coerce_val(l_raw, types::I64);
                    let r_ptr = self.coerce_val(r_raw, types::I64);
                    match op {
                        BinaryOp::Add => {
                            if let Some(&fref) = self.func_refs.get("viyal_str_concat") {
                                let call = self.builder.ins().call(fref, &[l_ptr, r_ptr]);
                                return self.builder.inst_results(call)[0];
                            }
                        }
                        BinaryOp::Eq => {
                            if let Some(&fref) = self.func_refs.get("viyal_str_eq") {
                                let call = self.builder.ins().call(fref, &[l_ptr, r_ptr]);
                                return self.builder.inst_results(call)[0];
                            }
                        }
                        BinaryOp::NotEq => {
                            if let Some(&fref) = self.func_refs.get("viyal_str_eq") {
                                let call = self.builder.ins().call(fref, &[l_ptr, r_ptr]);
                                let eq = self.builder.inst_results(call)[0];
                                let one = self.builder.ins().iconst(types::I8, 1);
                                return self.builder.ins().bxor(eq, one);
                            }
                        }
                        _ => {}
                    }
                }

                let l_ty = self.builder.func.dfg.value_type(l_raw);
                let r_ty = self.builder.func.dfg.value_type(r_raw);
                let is_float = l_ty == types::F64 || r_ty == types::F64;

                if is_float {
                    let l = self.coerce_val(l_raw, types::F64);
                    let r = self.coerce_val(r_raw, types::F64);
                    match op {
                        BinaryOp::Add => self.builder.ins().fadd(l, r),
                        BinaryOp::Sub => self.builder.ins().fsub(l, r),
                        BinaryOp::Mul => self.builder.ins().fmul(l, r),
                        BinaryOp::Div => self.builder.ins().fdiv(l, r),
                        BinaryOp::Eq => self.builder.ins().fcmp(FloatCC::Equal, l, r),
                        BinaryOp::NotEq => self.builder.ins().fcmp(FloatCC::NotEqual, l, r),
                        BinaryOp::Less => self.builder.ins().fcmp(FloatCC::LessThan, l, r),
                        BinaryOp::Greater => self.builder.ins().fcmp(FloatCC::GreaterThan, l, r),
                        BinaryOp::LessEq => {
                            self.builder.ins().fcmp(FloatCC::LessThanOrEqual, l, r)
                        }
                        BinaryOp::GreaterEq => {
                            self.builder.ins().fcmp(FloatCC::GreaterThanOrEqual, l, r)
                        }
                        BinaryOp::And => self.builder.ins().band(l, r),
                        BinaryOp::Or => self.builder.ins().bor(l, r),
                        BinaryOp::Assign => r,
                    }
                } else {
                    let l = self.coerce_val(l_raw, types::I64);
                    let r = self.coerce_val(r_raw, types::I64);
                    match op {
                        BinaryOp::Add => self.builder.ins().iadd(l, r),
                        BinaryOp::Sub => self.builder.ins().isub(l, r),
                        BinaryOp::Mul => self.builder.ins().imul(l, r),
                        BinaryOp::Div => self.builder.ins().sdiv(l, r),
                        BinaryOp::Eq => self.builder.ins().icmp(IntCC::Equal, l, r),
                        BinaryOp::NotEq => self.builder.ins().icmp(IntCC::NotEqual, l, r),
                        BinaryOp::Less => self.builder.ins().icmp(IntCC::SignedLessThan, l, r),
                        BinaryOp::Greater => {
                            self.builder.ins().icmp(IntCC::SignedGreaterThan, l, r)
                        }
                        BinaryOp::LessEq => {
                            self.builder.ins().icmp(IntCC::SignedLessThanOrEqual, l, r)
                        }
                        BinaryOp::GreaterEq => {
                            self.builder.ins().icmp(IntCC::SignedGreaterThanOrEqual, l, r)
                        }
                        BinaryOp::And => self.builder.ins().band(l, r),
                        BinaryOp::Or => self.builder.ins().bor(l, r),
                        BinaryOp::Assign => r,
                    }
                }
            }

            Rvalue::Call { func, args } => {
                let callee_name = match func {
                    Operand::Constant(Literal::String(s)) => s.clone(),
                    Operand::Copy(local) => {
                        // Indirect closure call: layout is [fn_ptr, cap_0, cap_1, ...]
                        let raw_closure = self.translate_operand(&Operand::Copy(*local));
                        let closure_ptr = self.coerce_val(raw_closure, types::I64);
                        let fn_ptr = self.builder.ins().load(
                            types::I64,
                            MemFlags::trusted(),
                            closure_ptr,
                            0,
                        );
                        let mut sig = cranelift_codegen::ir::Signature::new(
                            self.builder.func.signature.call_conv,
                        );
                        sig.params.push(AbiParam::new(types::I64)); // __env
                        let mut call_args = vec![closure_ptr];
                        for a in args {
                            let v = self.translate_operand(a);
                            let v_ty = self.builder.func.dfg.value_type(v);
                            sig.params.push(AbiParam::new(v_ty));
                            call_args.push(v);
                        }
                        sig.returns.push(AbiParam::new(types::I64));
                        let sig_ref = self.builder.import_signature(sig);
                        let call = self
                            .builder
                            .ins()
                            .call_indirect(sig_ref, fn_ptr, &call_args);
                        let results = self.builder.inst_results(call);
                        return if results.is_empty() {
                            self.builder.ins().iconst(types::I64, 0)
                        } else {
                            results[0]
                        };
                    }
                    _ => return self.builder.ins().iconst(types::I64, 0),
                };

                // Dispatch typed print helpers when calling `print`
                if callee_name == "print" && !args.is_empty() {
                    let arg_val = self.translate_operand(&args[0]);
                    let arg_cl_ty = self.builder.func.dfg.value_type(arg_val);
                    let arg_ast_ty = self.operand_ast_type(&args[0], mir_fn);
                    let helper_name = if arg_cl_ty == types::F64 {
                        "print_f64"
                    } else if arg_cl_ty == types::I8 {
                        "print_bool"
                    } else if arg_ast_ty.as_ref().is_some_and(is_string_type) {
                        "print_str"
                    } else {
                        "print"
                    };

                    if let Some(&func_ref) = self
                        .func_refs
                        .get(helper_name)
                        .or_else(|| self.func_refs.get("print"))
                    {
                        let call = self.builder.ins().call(func_ref, &[arg_val]);
                        let results = self.builder.inst_results(call);
                        return if results.is_empty() {
                            self.builder.ins().iconst(types::I64, 0)
                        } else {
                            results[0]
                        };
                    }
                }

                if let Some(&func_ref) = self.func_refs.get(&callee_name) {
                    let target_sig = &self.builder.func.dfg.ext_funcs[func_ref].signature;
                    let sig_params: Vec<types::Type> = self.builder.func.dfg.signatures[*target_sig]
                        .params
                        .iter()
                        .map(|p| p.value_type)
                        .collect();

                    let mut arg_vals = Vec::with_capacity(args.len());
                    for (i, a) in args.iter().enumerate() {
                        let v = self.translate_operand(a);
                        let coerced = if let Some(&expected_ty) = sig_params.get(i) {
                            self.coerce_val(v, expected_ty)
                        } else {
                            v
                        };
                        arg_vals.push(coerced);
                    }
                    let call = self.builder.ins().call(func_ref, &arg_vals);
                    let results = self.builder.inst_results(call);
                    if results.is_empty() {
                        self.builder.ins().iconst(types::I64, 0)
                    } else {
                        results[0]
                    }
                } else {
                    if callee_name.starts_with("viyal_")
                        && !self.unsupported_calls.contains(&callee_name)
                    {
                        self.unsupported_calls.push(callee_name);
                    }
                    self.builder.ins().iconst(types::I64, 0)
                }
            }

            Rvalue::MethodCall(obj, method_name, args) => {
                let class_name = if let Operand::Copy(local) = obj {
                    if let Type::Named(name, _) = &mir_fn.locals[local.0].ty {
                        name.clone()
                    } else {
                        "Main".to_string()
                    }
                } else {
                    "Main".to_string()
                };

                let callee_name = format!("{}::{}", class_name, method_name);
                if let Some(&func_ref) = self.func_refs.get(&callee_name) {
                    let mut arg_vals: Vec<Value> = vec![self.translate_operand(obj)];
                    arg_vals.extend(args.iter().map(|a| self.translate_operand(a)));
                    let call = self.builder.ins().call(func_ref, &arg_vals);
                    let results = self.builder.inst_results(call);
                    if results.is_empty() {
                        self.builder.ins().iconst(types::I64, 0)
                    } else {
                        results[0]
                    }
                } else {
                    self.builder.ins().iconst(types::I64, 0)
                }
            }

            Rvalue::New(class_name, args) => {
                if let Some(class) = self.mir_program.classes.get(class_name) {
                    let size = (class.fields.len().max(1) as i64) * 8;
                    let size_val = self.builder.ins().iconst(types::I64, size);

                    if let Some(&malloc_ref) = self.func_refs.get("malloc") {
                        let call = self.builder.ins().call(malloc_ref, &[size_val]);
                        let ptr = self.builder.inst_results(call)[0];

                        for (i, arg) in args.iter().enumerate() {
                            if i < class.fields.len() {
                                let arg_val = self.translate_operand(arg);
                                let offset = (i * 8) as i32;
                                self.builder
                                    .ins()
                                    .store(MemFlags::trusted(), arg_val, ptr, offset);
                            }
                        }
                        ptr
                    } else {
                        self.builder.ins().iconst(types::I64, 0)
                    }
                } else {
                    self.builder.ins().iconst(types::I64, 0)
                }
            }

            Rvalue::PropertyAccess(obj, prop) => {
                let ptr = self.translate_operand(obj);
                let class_name = if let Operand::Copy(local) = obj {
                    if let Type::Named(name, _) = &mir_fn.locals[local.0].ty {
                        Some(name.clone())
                    } else {
                        None
                    }
                } else {
                    None
                };

                if let Some(class_name) = class_name {
                    if let Some(class) = self.mir_program.classes.get(&class_name) {
                        if let Some(idx) = class.fields.iter().position(|f| f == prop) {
                            let offset = (idx * 8) as i32;
                            return self.builder.ins().load(
                                types::I64,
                                MemFlags::trusted(),
                                ptr,
                                offset,
                            );
                        }
                    }
                }

                self.builder.ins().iconst(types::I64, 0)
            }

            Rvalue::PropertyAssign(obj, prop, val_op) => {
                let ptr = self.translate_operand(obj);
                let val = self.translate_operand(val_op);
                let class_name = if let Operand::Copy(local) = obj {
                    if let Type::Named(name, _) = &mir_fn.locals[local.0].ty {
                        Some(name.clone())
                    } else {
                        None
                    }
                } else {
                    None
                };

                if let Some(class_name) = class_name {
                    if let Some(class) = self.mir_program.classes.get(&class_name) {
                        if let Some(idx) = class.fields.iter().position(|f| f == prop) {
                            let offset = (idx * 8) as i32;
                            self.builder
                                .ins()
                                .store(MemFlags::trusted(), val, ptr, offset);
                            return val;
                        }
                    }
                }

                self.builder.ins().iconst(types::I64, 0)
            }

            Rvalue::Array(elements) => {
                let len = elements.len() as i64;
                let size_bytes = 8 + len * 8;
                if let Some(&malloc_ref) = self.func_refs.get("malloc") {
                    let size_val = self.builder.ins().iconst(types::I64, size_bytes);
                    let call = self.builder.ins().call(malloc_ref, &[size_val]);
                    let ptr = self.builder.inst_results(call)[0];

                    let len_val = self.builder.ins().iconst(types::I64, len);
                    self.builder
                        .ins()
                        .store(MemFlags::trusted(), len_val, ptr, 0);

                    for (i, el) in elements.iter().enumerate() {
                        let el_val = self.translate_operand(el);
                        let el_i64 = self.coerce_val(el_val, types::I64);
                        let offset = 8 + (i as i32) * 8;
                        self.builder
                            .ins()
                            .store(MemFlags::trusted(), el_i64, ptr, offset);
                    }
                    ptr
                } else {
                    self.builder.ins().iconst(types::I64, 0)
                }
            }

            Rvalue::Map(pairs) => {
                if let Some(&new_ref) = self.func_refs.get("viyal_map_new") {
                    let cap = self.builder.ins().iconst(types::I64, (pairs.len().max(4)) as i64);
                    let call = self.builder.ins().call(new_ref, &[cap]);
                    let map_ptr = self.builder.inst_results(call)[0];
                    let set_int_ref = self.func_refs.get("viyal_map_set").copied();
                    let set_str_ref = self.func_refs.get("viyal_map_set_str").copied();
                    for (k, v) in pairs {
                        let k_raw = self.translate_operand(k);
                        let k_val = self.coerce_val(k_raw, types::I64);
                        let v_raw = self.translate_operand(v);
                        let v_val = self.coerce_val(v_raw, types::I64);
                        let is_str = self.operand_ast_type(v, mir_fn).as_ref().is_some_and(is_string_type);
                        let set_ref = if is_str {
                            set_str_ref.or(set_int_ref)
                        } else {
                            set_int_ref
                        };
                        if let Some(fref) = set_ref {
                            self.builder.ins().call(fref, &[map_ptr, k_val, v_val]);
                        }
                    }
                    return map_ptr;
                }
                self.builder.ins().iconst(types::I64, 0)
            }

            Rvalue::Index(arr, idx) => {
                let is_map = matches!(
                    self.operand_ast_type(arr, mir_fn),
                    Some(Type::Map(_, _))
                );
                let ptr = self.translate_operand(arr);
                let idx_raw = self.translate_operand(idx);
                let idx_val = self.coerce_val(idx_raw, types::I64);

                if is_map {
                    if let Some(&get_ref) = self.func_refs.get("viyal_map_get") {
                        let call = self.builder.ins().call(get_ref, &[ptr, idx_val]);
                        return self.builder.inst_results(call)[0];
                    }
                }

                // Emit bounds check: 0 <= idx < len
                let len_val = self
                    .builder
                    .ins()
                    .load(types::I64, MemFlags::trusted(), ptr, 0);
                let in_bounds =
                    self.builder
                        .ins()
                        .icmp(IntCC::UnsignedLessThan, idx_val, len_val);
                let ok_block = self.builder.create_block();
                let oob_block = self.builder.create_block();
                self.builder.ins().brif(in_bounds, ok_block, &[], oob_block, &[]);

                self.builder.switch_to_block(oob_block);
                self.builder.ins().trap(TrapCode::unwrap_user(2));

                self.builder.switch_to_block(ok_block);
                let eight = self.builder.ins().iconst(types::I64, 8);
                let offset = self.builder.ins().imul(idx_val, eight);
                let ptr_plus_offset = self.builder.ins().iadd(ptr, offset);
                self.builder
                    .ins()
                    .load(types::I64, MemFlags::trusted(), ptr_plus_offset, 8)
            }

            Rvalue::IndexAssign(arr, idx, val_op) => {
                let is_map = matches!(
                    self.operand_ast_type(arr, mir_fn),
                    Some(Type::Map(_, _))
                );
                let ptr = self.translate_operand(arr);
                let idx_raw = self.translate_operand(idx);
                let idx_val = self.coerce_val(idx_raw, types::I64);
                let val = self.translate_operand(val_op);

                if is_map {
                    if let Some(&set_ref) = self.func_refs.get("viyal_map_set") {
                        let val_i64 = self.coerce_val(val, types::I64);
                        self.builder.ins().call(set_ref, &[ptr, idx_val, val_i64]);
                        return val;
                    }
                }

                let len_val = self
                    .builder
                    .ins()
                    .load(types::I64, MemFlags::trusted(), ptr, 0);
                let in_bounds =
                    self.builder
                        .ins()
                        .icmp(IntCC::UnsignedLessThan, idx_val, len_val);
                let ok_block = self.builder.create_block();
                let oob_block = self.builder.create_block();
                self.builder.ins().brif(in_bounds, ok_block, &[], oob_block, &[]);

                self.builder.switch_to_block(oob_block);
                self.builder.ins().trap(TrapCode::unwrap_user(2));

                self.builder.switch_to_block(ok_block);
                let eight = self.builder.ins().iconst(types::I64, 8);
                let offset = self.builder.ins().imul(idx_val, eight);
                let ptr_plus_offset = self.builder.ins().iadd(ptr, offset);
                self.builder
                    .ins()
                    .store(MemFlags::trusted(), val, ptr_plus_offset, 8);
                val
            }

            Rvalue::Length(arr) => {
                let ptr = self.translate_operand(arr);
                self.builder
                    .ins()
                    .load(types::I64, MemFlags::trusted(), ptr, 0)
            }

            Rvalue::Try(inner) | Rvalue::Await(inner) => self.translate_operand(inner),

            Rvalue::Closure(fn_name, captures) => {
                let total_bytes = ((1 + captures.len()) * 8) as i64;
                if let (Some(&malloc_ref), Some(&fn_ref)) =
                    (self.func_refs.get("malloc"), self.func_refs.get(fn_name))
                {
                    let size_val = self.builder.ins().iconst(types::I64, total_bytes);
                    let call = self.builder.ins().call(malloc_ref, &[size_val]);
                    let ptr = self.builder.inst_results(call)[0];
                    let fn_ptr = self.builder.ins().func_addr(types::I64, fn_ref);
                    self.builder
                        .ins()
                        .store(MemFlags::trusted(), fn_ptr, ptr, 0);
                    for (i, cap) in captures.iter().enumerate() {
                        let cap_raw = self.translate_operand(cap);
                        let cap_val = self.coerce_val(cap_raw, types::I64);
                        let offset = ((i + 1) * 8) as i32;
                        self.builder
                            .ins()
                            .store(MemFlags::trusted(), cap_val, ptr, offset);
                    }
                    ptr
                } else {
                    self.builder.ins().iconst(types::I64, 0)
                }
            }

            Rvalue::EnvLoad(idx) => {
                let env_ptr = if let Some(&(var, _)) = self.vars.get(&0) {
                    self.builder.use_var(var)
                } else {
                    self.builder.ins().iconst(types::I64, 0)
                };
                let offset = ((idx + 1) * 8) as i32;
                self.builder
                    .ins()
                    .load(types::I64, MemFlags::trusted(), env_ptr, offset)
            }
        }
    }

    fn translate_operand(&mut self, operand: &Operand) -> Value {
        match operand {
            Operand::Constant(lit) => match lit {
                Literal::Integer(i) => self.builder.ins().iconst(types::I64, *i),
                Literal::Float(f) => self.builder.ins().f64const(*f),
                Literal::Boolean(b) => {
                    self.builder
                        .ins()
                        .iconst(types::I8, if *b { 1 } else { 0 })
                }
                Literal::String(s) => {
                    if let Some(&gv) = self.data_refs.get(s) {
                        self.builder.ins().symbol_value(types::I64, gv)
                    } else {
                        self.builder.ins().iconst(types::I64, 0)
                    }
                }
                Literal::Null => self.builder.ins().iconst(types::I64, 0),
            },
            Operand::Copy(local) => {
                if let Some(&(var, _)) = self.vars.get(&local.0) {
                    self.builder.use_var(var)
                } else {
                    self.builder.ins().iconst(types::I64, 0)
                }
            }
        }
    }

    fn translate_terminator(&mut self, term: &Terminator, mir_fn: &MirFunction) {
        match term {
            Terminator::Return { value } => {
                if let Some(mark_val) = self.arena_mark {
                    if let Some(&reset_ref) = self.func_refs.get("viyal_arena_reset") {
                        self.builder.ins().call(reset_ref, &[mark_val]);
                    }
                }
                if let Some(expected_ret) = viyal_type_to_cl(&mir_fn.return_type) {
                    let raw = if let Some(operand) = value {
                        self.translate_operand(operand)
                    } else {
                        self.builder.ins().iconst(types::I64, 0)
                    };
                    let coerced = self.coerce_val(raw, expected_ret);
                    self.builder.ins().return_(&[coerced]);
                } else {
                    self.builder.ins().return_(&[]);
                }
            }

            Terminator::Goto { target } => {
                let target_block = *self.blocks.get(target).expect("Goto target not found");
                self.builder.ins().jump(target_block, &[]);
            }

            Terminator::If {
                cond,
                then_target,
                else_target,
            } => {
                let cond_val = self.translate_operand(cond);
                let then_block = *self
                    .blocks
                    .get(then_target)
                    .expect("If then block not found");
                let else_block = *self
                    .blocks
                    .get(else_target)
                    .expect("If else block not found");
                self.builder
                    .ins()
                    .brif(cond_val, then_block, &[], else_block, &[]);
            }

            Terminator::IfOk {
                val,
                then_target,
                else_target,
            } => {
                let v = self.translate_operand(val);
                let then_block = *self
                    .blocks
                    .get(then_target)
                    .expect("IfOk then block not found");
                let else_block = *self
                    .blocks
                    .get(else_target)
                    .expect("IfOk else block not found");
                self.builder.ins().brif(v, then_block, &[], else_block, &[]);
            }

            Terminator::Unreachable => {
                let trap = TrapCode::unwrap_user(1);
                self.builder.ins().trap(trap);
            }
        }
    }
}

// ─── String Literal Collection ────────────────────────────────────────────────

fn collect_operand_strings(op: &Operand, out: &mut HashSet<String>) {
    if let Operand::Constant(Literal::String(s)) = op {
        out.insert(s.clone());
    }
}

fn collect_program_strings(program: &MirProgram) -> HashSet<String> {
    let mut strings = HashSet::new();
    for mir_fn in program.functions.values() {
        for bb in &mir_fn.basic_blocks {
            for Statement::Assign(_, rvalue) in &bb.statements {
                match rvalue {
                    Rvalue::Use(op)
                    | Rvalue::Try(op)
                    | Rvalue::Await(op)
                    | Rvalue::Length(op) => {
                        collect_operand_strings(op, &mut strings);
                    }
                    Rvalue::BinaryOp(_, l, r) => {
                        collect_operand_strings(l, &mut strings);
                        collect_operand_strings(r, &mut strings);
                    }
                    Rvalue::Call { args, .. }
                    | Rvalue::Array(args)
                    | Rvalue::New(_, args)
                    | Rvalue::Closure(_, args) => {
                        for a in args {
                            collect_operand_strings(a, &mut strings);
                        }
                    }
                    Rvalue::EnvLoad(_) => {}
                    Rvalue::MethodCall(obj, _, args) => {
                        collect_operand_strings(obj, &mut strings);
                        for a in args {
                            collect_operand_strings(a, &mut strings);
                        }
                    }
                    Rvalue::PropertyAccess(obj, _) | Rvalue::Index(obj, _) => {
                        collect_operand_strings(obj, &mut strings);
                    }
                    Rvalue::PropertyAssign(obj, _, v) => {
                        collect_operand_strings(obj, &mut strings);
                        collect_operand_strings(v, &mut strings);
                    }
                    Rvalue::IndexAssign(obj, i, v) => {
                        collect_operand_strings(obj, &mut strings);
                        collect_operand_strings(i, &mut strings);
                        collect_operand_strings(v, &mut strings);
                    }
                    Rvalue::Map(pairs) => {
                        for (k, v) in pairs {
                            collect_operand_strings(k, &mut strings);
                            collect_operand_strings(v, &mut strings);
                        }
                    }
                }
            }
            match &bb.terminator {
                Terminator::If { cond, .. } | Terminator::IfOk { val: cond, .. } => {
                    collect_operand_strings(cond, &mut strings);
                }
                Terminator::Return { value: Some(op) } => {
                    collect_operand_strings(op, &mut strings);
                }
                _ => {}
            }
        }
    }
    strings
}

// ─── Two-Pass Compile API ─────────────────────────────────────────────────────

pub fn declare_mir_function<M: Module>(
    module: &mut M,
    mir_fn: &MirFunction,
) -> Result<FuncId, String> {
    let mut sig = module.make_signature();
    for &param_local in &mir_fn.params {
        let cl_ty =
            viyal_type_to_cl(&Some(mir_fn.locals[param_local.0].ty.clone())).unwrap_or(types::I64);
        sig.params.push(AbiParam::new(cl_ty));
    }
    if let Some(ret_ty) = &mir_fn.return_type {
        if let Some(cl_ty) = viyal_type_to_cl(&Some(ret_ty.clone())) {
            sig.returns.push(AbiParam::new(cl_ty));
        }
    }
    module
        .declare_function(&mir_fn.name, Linkage::Export, &sig)
        .map_err(|e| format!("Failed to declare '{}': {}", mir_fn.name, e))
}

pub fn compile_mir_function<M: Module>(
    module: &mut M,
    fb_ctx: &mut FunctionBuilderContext,
    ctx: &mut Context,
    mir_fn: &MirFunction,
    func_ids: &HashMap<String, FuncId>,
    data_ids: &HashMap<String, DataId>,
    program: &MirProgram,
) -> Result<FuncId, String> {
    let func_id = *func_ids
        .get(&mir_fn.name)
        .ok_or_else(|| format!("'{}' was not declared in Pass 1", mir_fn.name))?;

    let mut sig = module.make_signature();
    for &param_local in &mir_fn.params {
        let cl_ty =
            viyal_type_to_cl(&Some(mir_fn.locals[param_local.0].ty.clone())).unwrap_or(types::I64);
        sig.params.push(AbiParam::new(cl_ty));
    }
    if let Some(ret_ty) = &mir_fn.return_type {
        if let Some(cl_ty) = viyal_type_to_cl(&Some(ret_ty.clone())) {
            sig.returns.push(AbiParam::new(cl_ty));
        }
    }

    ctx.func = Function::with_name_signature(UserFuncName::user(0, func_id.as_u32()), sig);

    let mut func_refs = HashMap::new();
    for (name, &id) in func_ids {
        let func_ref = module.declare_func_in_func(id, &mut ctx.func);
        func_refs.insert(name.clone(), func_ref);
    }

    let mut data_refs = HashMap::new();
    for (s, &id) in data_ids {
        let gv = module.declare_data_in_func(id, &mut ctx.func);
        data_refs.insert(s.clone(), gv);
    }

    {
        let builder = FunctionBuilder::new(&mut ctx.func, fb_ctx);
        let translator = FunctionTranslator::new(builder, func_refs, data_refs, program);
        let unsupported = translator.translate(mir_fn);
        if !unsupported.is_empty() {
            return Err(format!(
                "Unsupported native stdlib function(s) in Cranelift backend: {}",
                unsupported.join(", ")
            ));
        }
    }

    module
        .define_function(func_id, ctx)
        .map_err(|e| format!("Failed to define '{}': {}", mir_fn.name, e))?;

    ctx.clear();
    Ok(func_id)
}

pub fn compile_mir_program<M: Module>(
    module: &mut M,
    fb_ctx: &mut FunctionBuilderContext,
    ctx: &mut Context,
    program: &MirProgram,
) -> Result<HashMap<String, FuncId>, String> {
    let mut func_ids: HashMap<String, FuncId> = HashMap::new();

    let mut declare_fn = |name: &str, params: &[types::Type], ret: types::Type| {
        let mut sig = module.make_signature();
        for &p in params {
            sig.params.push(AbiParam::new(p));
        }
        sig.returns.push(AbiParam::new(ret));
        if let Ok(id) = module.declare_function(name, Linkage::Import, &sig) {
            func_ids.insert(name.to_string(), id);
        }
    };

    declare_fn("print", &[types::I64], types::I64);
    declare_fn("print_f64", &[types::F64], types::I64);
    declare_fn("print_bool", &[types::I8], types::I64);
    declare_fn("print_str", &[types::I64], types::I64);
    declare_fn("malloc", &[types::I64], types::I64);

    // Native string, math, fs, time, os, and map helpers
    declare_fn("viyal_str_concat", &[types::I64, types::I64], types::I64);
    declare_fn("viyal_str_eq", &[types::I64, types::I64], types::I8);
    declare_fn("viyal_str_len", &[types::I64], types::I64);
    declare_fn("viyal_str_contains", &[types::I64, types::I64], types::I8);
    declare_fn("viyal_math_abs", &[types::I64], types::I64);
    declare_fn("viyal_math_min", &[types::I64, types::I64], types::I64);
    declare_fn("viyal_math_max", &[types::I64, types::I64], types::I64);
    declare_fn("viyal_math_sqrt", &[types::F64], types::F64);
    declare_fn("viyal_math_pow", &[types::F64, types::F64], types::F64);
    declare_fn("viyal_math_floor", &[types::F64], types::F64);
    declare_fn("viyal_math_ceil", &[types::F64], types::F64);
    declare_fn("viyal_fs_exists", &[types::I64], types::I8);
    declare_fn("viyal_fs_writeText", &[types::I64, types::I64], types::I64);
    declare_fn("viyal_fs_readText", &[types::I64], types::I64);
    declare_fn("viyal_time_nowMillis", &[], types::I64);
    declare_fn("viyal_os_exit", &[types::I64], types::I64);
    declare_fn("viyal_map_new", &[types::I64], types::I64);
    declare_fn("viyal_map_set", &[types::I64, types::I64, types::I64], types::I64);
    declare_fn("viyal_map_set_str", &[types::I64, types::I64, types::I64], types::I64);
    declare_fn("viyal_map_get", &[types::I64, types::I64], types::I64);
    declare_fn("viyal_json_stringify", &[types::I64], types::I64);
    declare_fn("viyal_collections_range", &[types::I64, types::I64], types::I64);
    declare_fn("viyal_collections_reverse", &[types::I64], types::I64);
    declare_fn("viyal_collections_unique", &[types::I64], types::I64);
    declare_fn("viyal_collections_contains", &[types::I64, types::I64], types::I8);
    declare_fn("viyal_collections_keys", &[types::I64], types::I64);
    declare_fn("viyal_collections_hasKey", &[types::I64, types::I64], types::I8);
    declare_fn("viyal_encoding_hexEncode", &[types::I64], types::I64);
    declare_fn("viyal_encoding_hexDecode", &[types::I64], types::I64);
    declare_fn("viyal_encoding_base64Encode", &[types::I64], types::I64);
    declare_fn("viyal_encoding_base64Decode", &[types::I64], types::I64);
    declare_fn("viyal_encoding_fnv1a", &[types::I64], types::I64);
    declare_fn("viyal_log_info", &[types::I64], types::I64);
    declare_fn("viyal_log_warn", &[types::I64], types::I64);
    declare_fn("viyal_log_error", &[types::I64], types::I64);
    declare_fn("viyal_log_debug", &[types::I64], types::I64);
    declare_fn("viyal_channel_create", &[], types::I64);
    declare_fn("viyal_channel_new", &[], types::I64);
    declare_fn("viyal_channel_send", &[types::I64, types::I64], types::I64);
    declare_fn("viyal_channel_recv", &[types::I64], types::I64);
    declare_fn("viyal_arena_mark", &[], types::I64);
    declare_fn("viyal_arena_reset", &[types::I64], types::I64);

    // Define read-only null-terminated string literals
    let mut data_ids: HashMap<String, DataId> = HashMap::new();
    for (idx, s) in collect_program_strings(program).into_iter().enumerate() {
        let sym_name = format!("__viyal_str_{}", idx);
        if let Ok(data_id) = module.declare_data(&sym_name, Linkage::Local, false, false) {
            let mut bytes = s.as_bytes().to_vec();
            bytes.push(0);
            let mut desc = DataDescription::new();
            desc.define(bytes.into_boxed_slice());
            module
                .define_data(data_id, &desc)
                .map_err(|e| format!("Failed to define string literal '{}': {}", sym_name, e))?;
            data_ids.insert(s, data_id);
        }
    }

    for (name, mir_fn) in &program.functions {
        let fid = declare_mir_function(module, mir_fn)?;
        func_ids.insert(name.clone(), fid);
    }

    for mir_fn in program.functions.values() {
        compile_mir_function(module, fb_ctx, ctx, mir_fn, &func_ids, &data_ids, program)?;
    }

    Ok(func_ids)
}
