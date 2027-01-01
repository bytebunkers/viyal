//! # High-level Intermediate Representation (HIR)
//!
//! Sits between the AST and MIR/Bytecode. Its primary jobs are:
//! - Expanding `type Alias = T` inline everywhere it is used
//! - Monomorphizing generic classes and functions (`Box<int>` -> `Box__int`)
//! - Desugaring `for x in list` and `for x in a..b` into `while` loops
//! - Desugaring `obj?.field` and `lhs ?? rhs` into explicit `if-null` branches

use ast::{
    BinaryOp, Decl, Expr, Field, Literal, MatchPattern, Method, Param, Program, Span, Spanned, Stmt,
    Type, UnaryOp,
};
use std::collections::{HashMap, HashSet};

#[derive(Debug, PartialEq, Clone)]
pub struct HirProgram {
    pub declarations: Vec<Spanned<HirDecl>>,
}

#[derive(Debug, PartialEq, Clone)]
pub enum HirDecl {
    Class {
        name: String,
        extends_class: Option<String>,
        implements_interfaces: Vec<String>,
        fields: Vec<Field>,
        primary_constructor: Vec<Param>,
        methods: Vec<HirMethod>,
        is_exported: bool,
    },
    Function(HirMethod, bool),
    VarDecl {
        is_final: bool,
        type_annot: Option<Type>,
        name: String,
        initializer: Option<Spanned<HirExpr>>,
        is_exported: bool,
    },
    Import {
        path: String,
        items: Vec<(String, Option<String>)>,
    },
}

#[derive(Debug, PartialEq, Clone)]
pub struct HirMethod {
    pub return_type: Option<Type>,
    pub name: String,
    pub params: Vec<Param>,
    pub body: Spanned<HirStmt>,
    pub is_async: bool,
}

#[derive(Debug, PartialEq, Clone)]
pub enum HirStmt {
    Expr(Spanned<HirExpr>),
    VarDecl {
        is_final: bool,
        type_annot: Option<Type>,
        name: String,
        initializer: Option<Spanned<HirExpr>>,
    },
    Block(Vec<Spanned<HirStmt>>),
    If {
        condition: Spanned<HirExpr>,
        then_branch: Box<Spanned<HirStmt>>,
        else_branch: Option<Box<Spanned<HirStmt>>>,
    },
    While {
        condition: Spanned<HirExpr>,
        body: Box<Spanned<HirStmt>>,
    },
    Return(Option<Spanned<HirExpr>>),
}

#[derive(Debug, PartialEq, Clone)]
pub enum HirExpr {
    Literal(Literal),
    Identifier(String),
    Binary(Box<Spanned<HirExpr>>, BinaryOp, Box<Spanned<HirExpr>>),
    Call(Box<Spanned<HirExpr>>, Vec<Spanned<HirExpr>>),
    PropertyAccess(Box<Spanned<HirExpr>>, String),
    PropertyAssign(Box<Spanned<HirExpr>>, String, Box<Spanned<HirExpr>>),
    New(String, Vec<Spanned<HirExpr>>),
    Array(Vec<Spanned<HirExpr>>),
    Index(Box<Spanned<HirExpr>>, Box<Spanned<HirExpr>>),
    IndexAssign(Box<Spanned<HirExpr>>, Box<Spanned<HirExpr>>, Box<Spanned<HirExpr>>),
    Length(Box<Spanned<HirExpr>>),
    Map(Vec<(Spanned<HirExpr>, Spanned<HirExpr>)>),
    Try(Box<Spanned<HirExpr>>),
    UnwrapOrElse(Box<Spanned<HirExpr>>, Box<Spanned<HirStmt>>),
    This,
    Super,
    Await(Box<Spanned<HirExpr>>),
    Lambda {
        params: Vec<Param>,
        return_type: Option<Type>,
        body: Box<Spanned<HirStmt>>,
    },
    Match(Box<Spanned<HirExpr>>, Vec<(MatchPattern, Spanned<HirExpr>)>),
    Block {
        stmts: Vec<Spanned<HirStmt>>,
        value: Box<Spanned<HirExpr>>,
    },
    If {
        condition: Box<Spanned<HirExpr>>,
        then_expr: Box<Spanned<HirExpr>>,
        else_expr: Box<Spanned<HirExpr>>,
    },
}

/// Lower an AST [`Program`] into a desugared, monomorphized [`HirProgram`].
pub fn lower_ast(program: &Program) -> HirProgram {
    let mut lowerer = HirLowerer::new(program);
    lowerer.lower(program)
}

fn mangle_type(ty: &Type) -> String {
    match ty {
        Type::Named(name, args) => {
            if args.is_empty() {
                name.clone()
            } else {
                let parts: Vec<String> = args.iter().map(mangle_type).collect();
                format!("{}__{}", name, parts.join("__"))
            }
        }
        Type::Array(inner) => format!("Arr_{}", mangle_type(inner)),
        Type::Map(k, v) => format!("Map_{}_{}", mangle_type(k), mangle_type(v)),
        Type::Nullable(inner) => format!("Null_{}", mangle_type(inner)),
        Type::Result(inner) => format!("Res_{}", mangle_type(inner)),
        Type::Option(inner) => format!("Opt_{}", mangle_type(inner)),
        Type::Function(params, ret) => {
            let p_str: Vec<String> = params.iter().map(mangle_type).collect();
            format!("Fn_{}__{}", p_str.join("_"), mangle_type(ret))
        }
    }
}

pub fn mangle_generic(base: &str, type_args: &[Type]) -> String {
    if type_args.is_empty() {
        base.to_string()
    } else {
        let suffix: Vec<String> = type_args.iter().map(mangle_type).collect();
        format!("{}__{}", base, suffix.join("__"))
    }
}

struct HirLowerer {
    type_aliases: HashMap<String, Type>,
    generic_classes: HashMap<String, (Span, Decl)>,
    generic_funcs: HashMap<String, (Span, Method, bool)>,
    class_instantiations: Vec<(String, Vec<Type>, Span)>,
    func_instantiations: Vec<(String, Vec<Type>, Span)>,
    seen_instantiations: HashSet<String>,
    temp_counter: usize,
}

impl HirLowerer {
    fn new(program: &Program) -> Self {
        let mut type_aliases = HashMap::new();
        for decl in &program.declarations {
            if let Decl::TypeAlias { name, target_type, .. } = &decl.node {
                type_aliases.insert(name.clone(), target_type.clone());
            }
        }

        let mut generic_classes = HashMap::new();
        let mut generic_funcs = HashMap::new();
        for decl in &program.declarations {
            match &decl.node {
                Decl::Class {
                    name, type_params, ..
                } if !type_params.is_empty() => {
                    generic_classes.insert(name.clone(), (decl.span.clone(), decl.node.clone()));
                }
                Decl::Function(method, is_exported) if !method.type_params.is_empty() => {
                    generic_funcs.insert(
                        method.name.clone(),
                        (decl.span.clone(), method.clone(), *is_exported),
                    );
                }
                _ => {}
            }
        }

        Self {
            type_aliases,
            generic_classes,
            generic_funcs,
            class_instantiations: Vec::new(),
            func_instantiations: Vec::new(),
            seen_instantiations: HashSet::new(),
            temp_counter: 0,
        }
    }

    fn next_temp(&mut self, prefix: &str) -> String {
        let id = self.temp_counter;
        self.temp_counter += 1;
        format!("__{}_{}", prefix, id)
    }

    fn resolve_type(&mut self, ty: &Type, subst: &HashMap<String, Type>, span: &Span) -> Type {
        let mut visited = HashSet::new();
        self.resolve_type_inner(ty, subst, span, &mut visited)
    }

    fn resolve_type_inner(
        &mut self,
        ty: &Type,
        subst: &HashMap<String, Type>,
        span: &Span,
        visited: &mut HashSet<String>,
    ) -> Type {
        match ty {
            Type::Named(name, args) => {
                if let Some(replacement) = subst.get(name) {
                    return replacement.clone();
                }
                if args.is_empty() && !visited.contains(name) {
                    if let Some(alias_target) = self.type_aliases.get(name).cloned() {
                        visited.insert(name.clone());
                        let res = self.resolve_type_inner(&alias_target, subst, span, visited);
                        visited.remove(name);
                        return res;
                    }
                }
                let resolved_args: Vec<Type> = args
                    .iter()
                    .map(|a| self.resolve_type_inner(a, subst, span, visited))
                    .collect();
                if !resolved_args.is_empty() && self.generic_classes.contains_key(name) {
                    let mangled = mangle_generic(name, &resolved_args);
                    if self.seen_instantiations.insert(format!("class:{}", mangled)) {
                        self.class_instantiations.push((
                            name.clone(),
                            resolved_args,
                            span.clone(),
                        ));
                    }
                    Type::Named(mangled, Vec::new())
                } else {
                    Type::Named(name.clone(), resolved_args)
                }
            }
            Type::Array(inner) => Type::Array(Box::new(self.resolve_type_inner(inner, subst, span, visited))),
            Type::Map(k, v) => Type::Map(
                Box::new(self.resolve_type_inner(k, subst, span, visited)),
                Box::new(self.resolve_type_inner(v, subst, span, visited)),
            ),
            Type::Nullable(inner) => {
                Type::Nullable(Box::new(self.resolve_type_inner(inner, subst, span, visited)))
            }
            Type::Result(inner) => {
                Type::Result(Box::new(self.resolve_type_inner(inner, subst, span, visited)))
            }
            Type::Option(inner) => {
                Type::Option(Box::new(self.resolve_type_inner(inner, subst, span, visited)))
            }
            Type::Function(params, ret) => Type::Function(
                params
                    .iter()
                    .map(|p| self.resolve_type_inner(p, subst, span, visited))
                    .collect(),
                Box::new(self.resolve_type_inner(ret, subst, span, visited)),
            ),
        }
    }

    fn lower(&mut self, program: &Program) -> HirProgram {
        let mut declarations = Vec::new();
        let empty_subst = HashMap::new();

        for decl in &program.declarations {
            match &decl.node {
                Decl::TypeAlias { .. } => {
                    // Type aliases expanded inline in HIR
                }
                Decl::Class { type_params, .. } if !type_params.is_empty() => {
                    // Monomorphized on demand from concrete instantiations
                }
                Decl::Function(method, _) if !method.type_params.is_empty() => {
                    // Monomorphized on demand from concrete instantiations
                }
                _ => {
                    if let Some(hir_decl) = self.lower_decl(&decl.node, &decl.span, &empty_subst) {
                        declarations.push(Spanned {
                            node: hir_decl,
                            span: decl.span.clone(),
                        });
                    }
                }
            }
        }

        // Process any monomorphized generic instantiations discovered (including transitive ones)
        let mut class_idx = 0;
        let mut func_idx = 0;
        while class_idx < self.class_instantiations.len() || func_idx < self.func_instantiations.len() {
            while class_idx < self.class_instantiations.len() {
                let (base_name, type_args, span) = self.class_instantiations[class_idx].clone();
                class_idx += 1;
                if let Some((_, Decl::Class {
                    name,
                    type_params,
                    extends_class,
                    implements_interfaces,
                    fields,
                    primary_constructor,
                    methods,
                    is_exported,
                })) = self.generic_classes.get(&base_name).cloned()
                {
                    let mut subst = HashMap::new();
                    for (tp, arg) in type_params.iter().zip(type_args.iter()) {
                        subst.insert(tp.clone(), arg.clone());
                    }
                    let mangled_name = mangle_generic(&name, &type_args);
                    let mono_decl = Decl::Class {
                        name: mangled_name,
                        type_params: Vec::new(),
                        extends_class,
                        implements_interfaces,
                        fields,
                        primary_constructor,
                        methods,
                        is_exported,
                    };
                    if let Some(hir_decl) = self.lower_decl(&mono_decl, &span, &subst) {
                        declarations.push(Spanned { node: hir_decl, span });
                    }
                }
            }

            while func_idx < self.func_instantiations.len() {
                let (base_name, type_args, span) = self.func_instantiations[func_idx].clone();
                func_idx += 1;
                if let Some((_, method, is_exported)) = self.generic_funcs.get(&base_name).cloned() {
                    let mut subst = HashMap::new();
                    for (tp, arg) in method.type_params.iter().zip(type_args.iter()) {
                        subst.insert(tp.clone(), arg.clone());
                    }
                    let mut mono_method = method;
                    mono_method.name = mangle_generic(&mono_method.name, &type_args);
                    mono_method.type_params = Vec::new();
                    let mono_decl = Decl::Function(mono_method, is_exported);
                    if let Some(hir_decl) = self.lower_decl(&mono_decl, &span, &subst) {
                        declarations.push(Spanned { node: hir_decl, span });
                    }
                }
            }
        }

        HirProgram { declarations }
    }

    fn lower_decl(
        &mut self,
        decl: &Decl,
        span: &Span,
        subst: &HashMap<String, Type>,
    ) -> Option<HirDecl> {
        match decl {
            Decl::TypeAlias { .. } => None,
            Decl::VarDecl {
                is_final,
                type_annot,
                name,
                initializer,
                is_exported,
            } => Some(HirDecl::VarDecl {
                is_final: *is_final,
                type_annot: type_annot.as_ref().map(|t| self.resolve_type(t, subst, span)),
                name: name.clone(),
                initializer: initializer.as_ref().map(|init| self.lower_expr(init, subst)),
                is_exported: *is_exported,
            }),
            Decl::Import { path, items } => Some(HirDecl::Import {
                path: path.clone(),
                items: items.clone(),
            }),
            Decl::Function(method, is_exported) => {
                let hir_method = self.lower_method(method, span, subst);
                Some(HirDecl::Function(hir_method, *is_exported))
            }
            Decl::Class {
                name,
                extends_class,
                implements_interfaces,
                fields,
                primary_constructor,
                methods,
                is_exported,
                ..
            } => {
                let resolved_fields = fields
                    .iter()
                    .map(|f| Field {
                        name: f.name.clone(),
                        field_type: self.resolve_type(&f.field_type, subst, span),
                        is_final: f.is_final,
                    })
                    .collect();

                let resolved_ctor = primary_constructor
                    .iter()
                    .map(|p| Param {
                        param_type: self.resolve_type(&p.param_type, subst, span),
                        name: p.name.clone(),
                    })
                    .collect();

                let resolved_methods = methods
                    .iter()
                    .map(|m| self.lower_method(m, span, subst))
                    .collect();

                Some(HirDecl::Class {
                    name: name.clone(),
                    extends_class: extends_class.clone(),
                    implements_interfaces: implements_interfaces.clone(),
                    fields: resolved_fields,
                    primary_constructor: resolved_ctor,
                    methods: resolved_methods,
                    is_exported: *is_exported,
                })
            }
        }
    }

    fn lower_method(
        &mut self,
        method: &Method,
        span: &Span,
        subst: &HashMap<String, Type>,
    ) -> HirMethod {
        let mut method_subst = subst.clone();
        for tp in &method.type_params {
            method_subst
                .entry(tp.clone())
                .or_insert_with(|| Type::Named("Any".to_string(), Vec::new()));
        }

        let return_type = method
            .return_type
            .as_ref()
            .map(|t| self.resolve_type(t, &method_subst, span));

        let params = method
            .params
            .iter()
            .map(|p| Param {
                param_type: self.resolve_type(&p.param_type, &method_subst, span),
                name: p.name.clone(),
            })
            .collect();

        let body = self.lower_stmt(&method.body, &method_subst);

        HirMethod {
            return_type,
            name: method.name.clone(),
            params,
            body,
            is_async: method.is_async,
        }
    }

    fn lower_stmt(&mut self, stmt: &Spanned<Stmt>, subst: &HashMap<String, Type>) -> Spanned<HirStmt> {
        let span = stmt.span.clone();
        let node = match &stmt.node {
            Stmt::Expr(e) => HirStmt::Expr(self.lower_expr(e, subst)),
            Stmt::VarDecl {
                is_final,
                type_annot,
                name,
                initializer,
            } => HirStmt::VarDecl {
                is_final: *is_final,
                type_annot: type_annot
                    .as_ref()
                    .map(|t| self.resolve_type(t, subst, &span)),
                name: name.clone(),
                initializer: initializer.as_ref().map(|e| self.lower_expr(e, subst)),
            },
            Stmt::Block(stmts) => {
                HirStmt::Block(stmts.iter().map(|s| self.lower_stmt(s, subst)).collect())
            }
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => HirStmt::If {
                condition: self.lower_expr(condition, subst),
                then_branch: Box::new(self.lower_stmt(then_branch, subst)),
                else_branch: else_branch
                    .as_ref()
                    .map(|b| Box::new(self.lower_stmt(b, subst))),
            },
            Stmt::While { condition, body } => HirStmt::While {
                condition: self.lower_expr(condition, subst),
                body: Box::new(self.lower_stmt(body, subst)),
            },
            Stmt::Return(opt_e) => HirStmt::Return(opt_e.as_ref().map(|e| self.lower_expr(e, subst))),

            // Desugar `for item in start..end { body }` into:
            // { var item = start; var __end = end; while (item < __end) { body; item = item + 1; } }
            Stmt::ForRange {
                item_name,
                start,
                end,
                body,
            } => {
                let start_hir = self.lower_expr(start, subst);
                let end_hir = self.lower_expr(end, subst);
                let body_hir = self.lower_stmt(body, subst);

                let init_item = Spanned {
                    node: HirStmt::VarDecl {
                        is_final: false,
                        type_annot: Some(Type::Named("int".to_string(), Vec::new())),
                        name: item_name.clone(),
                        initializer: Some(start_hir),
                    },
                    span: span.clone(),
                };
                let init_end = Spanned {
                    node: HirStmt::VarDecl {
                        is_final: true,
                        type_annot: Some(Type::Named("int".to_string(), Vec::new())),
                        name: "__end".to_string(),
                        initializer: Some(end_hir),
                    },
                    span: span.clone(),
                };
                let cond = Spanned {
                    node: HirExpr::Binary(
                        Box::new(Spanned {
                            node: HirExpr::Identifier(item_name.clone()),
                            span: span.clone(),
                        }),
                        BinaryOp::Less,
                        Box::new(Spanned {
                            node: HirExpr::Identifier("__end".to_string()),
                            span: span.clone(),
                        }),
                    ),
                    span: span.clone(),
                };
                let step = Spanned {
                    node: HirStmt::Expr(Spanned {
                        node: HirExpr::Binary(
                            Box::new(Spanned {
                                node: HirExpr::Identifier(item_name.clone()),
                                span: span.clone(),
                            }),
                            BinaryOp::Assign,
                            Box::new(Spanned {
                                node: HirExpr::Binary(
                                    Box::new(Spanned {
                                        node: HirExpr::Identifier(item_name.clone()),
                                        span: span.clone(),
                                    }),
                                    BinaryOp::Add,
                                    Box::new(Spanned {
                                        node: HirExpr::Literal(Literal::Integer(1)),
                                        span: span.clone(),
                                    }),
                                ),
                                span: span.clone(),
                            }),
                        ),
                        span: span.clone(),
                    }),
                    span: span.clone(),
                };
                let while_body = Spanned {
                    node: HirStmt::Block(vec![body_hir, step]),
                    span: span.clone(),
                };
                let while_stmt = Spanned {
                    node: HirStmt::While {
                        condition: cond,
                        body: Box::new(while_body),
                    },
                    span: span.clone(),
                };

                HirStmt::Block(vec![init_item, init_end, while_stmt])
            }

            // Desugar `for item in iterable { body }` into:
            // {
            //   var __iterable = iterable;
            //   var __index = 0;
            //   var __length = Length(__iterable);
            //   while (__index < __length) {
            //     var item = __iterable[__index];
            //     body;
            //     __index = __index + 1;
            //   }
            // }
            Stmt::ForIn {
                item_name,
                iterable,
                body,
            } => {
                let iter_var = self.next_temp("iterable");
                let idx_var = self.next_temp("index");
                let len_var = self.next_temp("length");

                let iter_hir = self.lower_expr(iterable, subst);
                let body_hir = self.lower_stmt(body, subst);

                let init_iter = Spanned {
                    node: HirStmt::VarDecl {
                        is_final: true,
                        type_annot: None,
                        name: iter_var.clone(),
                        initializer: Some(iter_hir),
                    },
                    span: span.clone(),
                };
                let init_idx = Spanned {
                    node: HirStmt::VarDecl {
                        is_final: false,
                        type_annot: Some(Type::Named("int".to_string(), Vec::new())),
                        name: idx_var.clone(),
                        initializer: Some(Spanned {
                            node: HirExpr::Literal(Literal::Integer(0)),
                            span: span.clone(),
                        }),
                    },
                    span: span.clone(),
                };
                let init_len = Spanned {
                    node: HirStmt::VarDecl {
                        is_final: true,
                        type_annot: Some(Type::Named("int".to_string(), Vec::new())),
                        name: len_var.clone(),
                        initializer: Some(Spanned {
                            node: HirExpr::Length(Box::new(Spanned {
                                node: HirExpr::Identifier(iter_var.clone()),
                                span: span.clone(),
                            })),
                            span: span.clone(),
                        }),
                    },
                    span: span.clone(),
                };
                let cond = Spanned {
                    node: HirExpr::Binary(
                        Box::new(Spanned {
                            node: HirExpr::Identifier(idx_var.clone()),
                            span: span.clone(),
                        }),
                        BinaryOp::Less,
                        Box::new(Spanned {
                            node: HirExpr::Identifier(len_var),
                            span: span.clone(),
                        }),
                    ),
                    span: span.clone(),
                };
                let bind_item = Spanned {
                    node: HirStmt::VarDecl {
                        is_final: false,
                        type_annot: None,
                        name: item_name.clone(),
                        initializer: Some(Spanned {
                            node: HirExpr::Index(
                                Box::new(Spanned {
                                    node: HirExpr::Identifier(iter_var),
                                    span: span.clone(),
                                }),
                                Box::new(Spanned {
                                    node: HirExpr::Identifier(idx_var.clone()),
                                    span: span.clone(),
                                }),
                            ),
                            span: span.clone(),
                        }),
                    },
                    span: span.clone(),
                };
                let step = Spanned {
                    node: HirStmt::Expr(Spanned {
                        node: HirExpr::Binary(
                            Box::new(Spanned {
                                node: HirExpr::Identifier(idx_var.clone()),
                                span: span.clone(),
                            }),
                            BinaryOp::Assign,
                            Box::new(Spanned {
                                node: HirExpr::Binary(
                                    Box::new(Spanned {
                                        node: HirExpr::Identifier(idx_var.clone()),
                                        span: span.clone(),
                                    }),
                                    BinaryOp::Add,
                                    Box::new(Spanned {
                                        node: HirExpr::Literal(Literal::Integer(1)),
                                        span: span.clone(),
                                    }),
                                ),
                                span: span.clone(),
                            }),
                        ),
                        span: span.clone(),
                    }),
                    span: span.clone(),
                };

                let while_stmt = Spanned {
                    node: HirStmt::While {
                        condition: cond,
                        body: Box::new(Spanned {
                            node: HirStmt::Block(vec![bind_item, body_hir, step]),
                            span: span.clone(),
                        }),
                    },
                    span: span.clone(),
                };

                HirStmt::Block(vec![init_iter, init_idx, init_len, while_stmt])
            }
        };

        Spanned { node, span }
    }

    fn lower_expr(&mut self, expr: &Spanned<Expr>, subst: &HashMap<String, Type>) -> Spanned<HirExpr> {
        let span = expr.span.clone();
        let node = match &expr.node {
            Expr::Literal(lit) => HirExpr::Literal(lit.clone()),
            Expr::Identifier(id) => HirExpr::Identifier(id.clone()),
            Expr::This => HirExpr::This,
            Expr::Super => HirExpr::Super,
            Expr::Await(inner) => HirExpr::Await(Box::new(self.lower_expr(inner, subst))),
            Expr::Lambda {
                params,
                return_type,
                body,
            } => HirExpr::Lambda {
                params: params
                    .iter()
                    .map(|p| Param {
                        param_type: self.resolve_type(&p.param_type, subst, &span),
                        name: p.name.clone(),
                    })
                    .collect(),
                return_type: return_type
                    .as_ref()
                    .map(|t| self.resolve_type(t, subst, &span)),
                body: Box::new(self.lower_stmt(body, subst)),
            },
            Expr::Binary(l, op, r) => match op {
                BinaryOp::And => HirExpr::If {
                    condition: Box::new(self.lower_expr(l, subst)),
                    then_expr: Box::new(self.lower_expr(r, subst)),
                    else_expr: Box::new(Spanned {
                        node: HirExpr::Literal(Literal::Boolean(false)),
                        span: span.clone(),
                    }),
                },
                BinaryOp::Or => HirExpr::If {
                    condition: Box::new(self.lower_expr(l, subst)),
                    then_expr: Box::new(Spanned {
                        node: HirExpr::Literal(Literal::Boolean(true)),
                        span: span.clone(),
                    }),
                    else_expr: Box::new(self.lower_expr(r, subst)),
                },
                _ => HirExpr::Binary(
                    Box::new(self.lower_expr(l, subst)),
                    op.clone(),
                    Box::new(self.lower_expr(r, subst)),
                ),
            },
            Expr::Unary(op, inner) => match op {
                UnaryOp::Neg => HirExpr::Binary(
                    Box::new(Spanned {
                        node: HirExpr::Literal(Literal::Integer(0)),
                        span: span.clone(),
                    }),
                    BinaryOp::Sub,
                    Box::new(self.lower_expr(inner, subst)),
                ),
                UnaryOp::Not => HirExpr::Binary(
                    Box::new(self.lower_expr(inner, subst)),
                    BinaryOp::Eq,
                    Box::new(Spanned {
                        node: HirExpr::Literal(Literal::Boolean(false)),
                        span: span.clone(),
                    }),
                ),
            },
            Expr::Call(target, type_args, args) => {
                let resolved_targs: Vec<Type> = type_args
                    .iter()
                    .map(|t| self.resolve_type(t, subst, &span))
                    .collect();
                let lowered_args: Vec<Spanned<HirExpr>> =
                    args.iter().map(|a| self.lower_expr(a, subst)).collect();

                if let Expr::Identifier(func_name) = &target.node {
                    if !resolved_targs.is_empty() && self.generic_funcs.contains_key(func_name) {
                        let mangled = mangle_generic(func_name, &resolved_targs);
                        if self.seen_instantiations.insert(format!("func:{}", mangled)) {
                            self.func_instantiations.push((
                                func_name.clone(),
                                resolved_targs,
                                span.clone(),
                            ));
                        }
                        return Spanned {
                            node: HirExpr::Call(
                                Box::new(Spanned {
                                    node: HirExpr::Identifier(mangled),
                                    span: target.span.clone(),
                                }),
                                lowered_args,
                            ),
                            span,
                        };
                    }
                }

                HirExpr::Call(Box::new(self.lower_expr(target, subst)), lowered_args)
            }
            Expr::PropertyAccess(obj, prop) => {
                HirExpr::PropertyAccess(Box::new(self.lower_expr(obj, subst)), prop.clone())
            }
            Expr::PropertyAssign(obj, prop, val) => HirExpr::PropertyAssign(
                Box::new(self.lower_expr(obj, subst)),
                prop.clone(),
                Box::new(self.lower_expr(val, subst)),
            ),
            Expr::SafePropertyAccess(obj, prop) => {
                // Desugar `obj?.prop` -> `{ var __safe = obj; if (__safe == null) null else __safe.prop }`
                let tmp = self.next_temp("safe");
                let lowered_obj = self.lower_expr(obj, subst);
                HirExpr::Block {
                    stmts: vec![Spanned {
                        node: HirStmt::VarDecl {
                            is_final: true,
                            type_annot: None,
                            name: tmp.clone(),
                            initializer: Some(lowered_obj),
                        },
                        span: span.clone(),
                    }],
                    value: Box::new(Spanned {
                        node: HirExpr::If {
                            condition: Box::new(Spanned {
                                node: HirExpr::Binary(
                                    Box::new(Spanned {
                                        node: HirExpr::Identifier(tmp.clone()),
                                        span: span.clone(),
                                    }),
                                    BinaryOp::Eq,
                                    Box::new(Spanned {
                                        node: HirExpr::Literal(Literal::Null),
                                        span: span.clone(),
                                    }),
                                ),
                                span: span.clone(),
                            }),
                            then_expr: Box::new(Spanned {
                                node: HirExpr::Literal(Literal::Null),
                                span: span.clone(),
                            }),
                            else_expr: Box::new(Spanned {
                                node: HirExpr::PropertyAccess(
                                    Box::new(Spanned {
                                        node: HirExpr::Identifier(tmp),
                                        span: span.clone(),
                                    }),
                                    prop.clone(),
                                ),
                                span: span.clone(),
                            }),
                        },
                        span: span.clone(),
                    }),
                }
            }
            Expr::NullCoalesce(lhs, rhs) => {
                // Desugar `lhs ?? rhs` -> `{ var __nc = lhs; if (__nc != null) __nc else rhs }`
                let tmp = self.next_temp("nc");
                let lowered_lhs = self.lower_expr(lhs, subst);
                let lowered_rhs = self.lower_expr(rhs, subst);
                HirExpr::Block {
                    stmts: vec![Spanned {
                        node: HirStmt::VarDecl {
                            is_final: true,
                            type_annot: None,
                            name: tmp.clone(),
                            initializer: Some(lowered_lhs),
                        },
                        span: span.clone(),
                    }],
                    value: Box::new(Spanned {
                        node: HirExpr::If {
                            condition: Box::new(Spanned {
                                node: HirExpr::Binary(
                                    Box::new(Spanned {
                                        node: HirExpr::Identifier(tmp.clone()),
                                        span: span.clone(),
                                    }),
                                    BinaryOp::NotEq,
                                    Box::new(Spanned {
                                        node: HirExpr::Literal(Literal::Null),
                                        span: span.clone(),
                                    }),
                                ),
                                span: span.clone(),
                            }),
                            then_expr: Box::new(Spanned {
                                node: HirExpr::Identifier(tmp),
                                span: span.clone(),
                            }),
                            else_expr: Box::new(lowered_rhs),
                        },
                        span: span.clone(),
                    }),
                }
            }
            Expr::New(class_name, type_args, args) => {
                let resolved_targs: Vec<Type> = type_args
                    .iter()
                    .map(|t| self.resolve_type(t, subst, &span))
                    .collect();
                let lowered_args: Vec<Spanned<HirExpr>> =
                    args.iter().map(|a| self.lower_expr(a, subst)).collect();

                let target_name = if !resolved_targs.is_empty() && self.generic_classes.contains_key(class_name) {
                    let mangled = mangle_generic(class_name, &resolved_targs);
                    if self.seen_instantiations.insert(format!("class:{}", mangled)) {
                        self.class_instantiations.push((
                            class_name.clone(),
                            resolved_targs,
                            span.clone(),
                        ));
                    }
                    mangled
                } else {
                    class_name.clone()
                };

                HirExpr::New(target_name, lowered_args)
            }
            Expr::Array(items) => {
                HirExpr::Array(items.iter().map(|i| self.lower_expr(i, subst)).collect())
            }
            Expr::Index(arr, idx) => HirExpr::Index(
                Box::new(self.lower_expr(arr, subst)),
                Box::new(self.lower_expr(idx, subst)),
            ),
            Expr::IndexAssign(arr, idx, val) => HirExpr::IndexAssign(
                Box::new(self.lower_expr(arr, subst)),
                Box::new(self.lower_expr(idx, subst)),
                Box::new(self.lower_expr(val, subst)),
            ),
            Expr::Map(pairs) => HirExpr::Map(
                pairs
                    .iter()
                    .map(|(k, v)| (self.lower_expr(k, subst), self.lower_expr(v, subst)))
                    .collect(),
            ),
            Expr::Try(inner) => HirExpr::Try(Box::new(self.lower_expr(inner, subst))),
            Expr::UnwrapOrElse(inner, stmt) => HirExpr::UnwrapOrElse(
                Box::new(self.lower_expr(inner, subst)),
                Box::new(self.lower_stmt(stmt, subst)),
            ),
            Expr::Match(target, arms) => HirExpr::Match(
                Box::new(self.lower_expr(target, subst)),
                arms.iter()
                    .map(|(pat, arm)| (pat.clone(), self.lower_expr(arm, subst)))
                    .collect(),
            ),
        };

        Spanned { node, span }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use parser::Parser;

    #[test]
    fn test_hir_desugars_and_monomorphizes() {
        let src = r#"
            type Age = int;
            class Box<T>(T value) {
                T get() { return value; }
            }
            void test() {
                var a: Age = 10;
                for i in 0..3 {}
                var b = new Box<int>(a);
                var x = b?.value ?? 5;
            }
        "#;
        let mut parser = Parser::new(src);
        let prog = parser.parse_program().unwrap();
        let hir = lower_ast(&prog);

        // TypeAlias removed, generic Box monomorphized to Box__int, test kept
        let class_names: Vec<String> = hir
            .declarations
            .iter()
            .filter_map(|d| match &d.node {
                HirDecl::Class { name, .. } => Some(name.clone()),
                _ => None,
            })
            .collect();
        assert!(class_names.contains(&"Box__int".to_string()));
        assert!(!class_names.contains(&"Box".to_string()));
    }
}
