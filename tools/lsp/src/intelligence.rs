use crate::diagnostics::byte_offset_to_position;
use ast::{Decl, Stmt};
use lsp_types::{
    CompletionItem, CompletionItemKind, Hover, HoverContents, Location, MarkupContent,
    MarkupKind, Position, Range, TextEdit, Url,
};
use parser::Parser;
use typechecker::TypeChecker;

fn position_to_byte_offset(text: &str, pos: Position) -> usize {
    let mut cur_line = 0;
    let mut cur_col = 0;
    for (byte_idx, ch) in text.char_indices() {
        if cur_line == pos.line && cur_col == pos.character {
            return byte_idx;
        }
        if ch == '\n' {
            if cur_line == pos.line {
                return byte_idx;
            }
            cur_line += 1;
            cur_col = 0;
        } else {
            cur_col += 1;
        }
    }
    text.len()
}

pub fn word_at_position(text: &str, pos: Position) -> Option<String> {
    let offset = position_to_byte_offset(text, pos);
    let bytes = text.as_bytes();
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';

    let mut start = offset.min(bytes.len());
    if start == bytes.len() && start > 0 && is_ident(bytes[start - 1]) {
        start -= 1;
    } else if start < bytes.len() && !is_ident(bytes[start]) && start > 0 && is_ident(bytes[start - 1]) {
        start -= 1;
    }
    if start >= bytes.len() || !is_ident(bytes[start]) {
        return None;
    }
    while start > 0 && is_ident(bytes[start - 1]) {
        start -= 1;
    }
    let mut end = start;
    while end < bytes.len() && is_ident(bytes[end]) {
        end += 1;
    }
    Some(text[start..end].to_string())
}

pub fn provide_hover(text: &str, pos: Position) -> Option<Hover> {
    let word = word_at_position(text, pos)?;
    let mut parser = Parser::new(text);
    let program = parser.parse_program().ok()?;
    let mut tc = TypeChecker::new();
    let _ = tc.check_program(&program);

    let mut info: Option<String> = None;

    if let Some(cls) = tc.env.classes.get(&word) {
        let methods: Vec<&String> = cls.methods.keys().collect();
        info = Some(format!(
            "```viyal\nclass {} // {} methods\n```",
            word,
            methods.len()
        ));
    } else if let Some(func) = tc.env.functions.get(&word) {
        let params: Vec<String> = func.params.iter().map(|t| t.to_string()).collect();
        let ret = func
            .return_type
            .as_ref()
            .map(|t| t.to_string())
            .unwrap_or_else(|| "void".to_string());
        info = Some(format!(
            "```viyal\n{} {}({})\n```",
            ret,
            word,
            params.join(", ")
        ));
    } else if let Some(ty) = tc.env.type_aliases.get(&word) {
        info = Some(format!("```viyal\ntype {} = {};\n```", word, ty));
    } else if [
        "math", "fs", "os", "time", "http", "json", "path", "process", "str", "channel",
        "collections", "encoding", "log", "csv", "url", "crypto", "bits", "text", "stats",
        "validate", "ini", "bytes",
    ]
    .contains(&word.as_str())
    {
        info = Some(format!("Standard library module `{}`", word));
    }

    info.map(|value| Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value,
        }),
        range: None,
    })
}

pub fn provide_formatting(text: &str) -> Option<Vec<TextEdit>> {
    let formatted = formatter::format(text).ok()?;
    let end_pos = byte_offset_to_position(text, text.len());
    Some(vec![TextEdit {
        range: Range {
            start: Position {
                line: 0,
                character: 0,
            },
            end: end_pos,
        },
        new_text: formatted,
    }])
}

fn dot_receiver_before(text: &str, pos: Position) -> Option<String> {
    let offset = position_to_byte_offset(text, pos).min(text.len());
    let prefix = &text[..offset];
    // Strip any partial identifier typed after '.'
    let trimmed = prefix.trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '_');
    let before_dot = trimmed.strip_suffix('.')?;
    let start = before_dot
        .rfind(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .map(|i| i + 1)
        .unwrap_or(0);
    let recv = before_dot[start..].trim();
    if recv.is_empty() {
        None
    } else {
        Some(recv.to_string())
    }
}

fn stdlib_member_completions(module: &str) -> Option<Vec<CompletionItem>> {
    let members: &[(&str, CompletionItemKind)] = match module {
        "math" => &[
            ("abs", CompletionItemKind::FUNCTION),
            ("sqrt", CompletionItemKind::FUNCTION),
            ("pow", CompletionItemKind::FUNCTION),
            ("floor", CompletionItemKind::FUNCTION),
            ("ceil", CompletionItemKind::FUNCTION),
            ("round", CompletionItemKind::FUNCTION),
            ("min", CompletionItemKind::FUNCTION),
            ("max", CompletionItemKind::FUNCTION),
            ("clamp", CompletionItemKind::FUNCTION),
            ("log", CompletionItemKind::FUNCTION),
            ("log2", CompletionItemKind::FUNCTION),
            ("log10", CompletionItemKind::FUNCTION),
            ("sin", CompletionItemKind::FUNCTION),
            ("cos", CompletionItemKind::FUNCTION),
            ("tan", CompletionItemKind::FUNCTION),
            ("PI", CompletionItemKind::CONSTANT),
            ("E", CompletionItemKind::CONSTANT),
            ("random", CompletionItemKind::FUNCTION),
        ],
        "fs" => &[
            ("readText", CompletionItemKind::FUNCTION),
            ("writeText", CompletionItemKind::FUNCTION),
            ("exists", CompletionItemKind::FUNCTION),
        ],
        "json" => &[
            ("parse", CompletionItemKind::FUNCTION),
            ("stringify", CompletionItemKind::FUNCTION),
        ],
        "str" => &[
            ("len", CompletionItemKind::FUNCTION),
            ("contains", CompletionItemKind::FUNCTION),
            ("split", CompletionItemKind::FUNCTION),
            ("trim", CompletionItemKind::FUNCTION),
            ("toUpper", CompletionItemKind::FUNCTION),
            ("toLower", CompletionItemKind::FUNCTION),
        ],
        "os" => &[("getenv", CompletionItemKind::FUNCTION)],
        "time" => &[
            ("now", CompletionItemKind::FUNCTION),
            ("nowMillis", CompletionItemKind::FUNCTION),
        ],
        "http" => &[
            ("get", CompletionItemKind::FUNCTION),
            ("post", CompletionItemKind::FUNCTION),
        ],
        "path" => &[
            ("join", CompletionItemKind::FUNCTION),
            ("dirname", CompletionItemKind::FUNCTION),
            ("basename", CompletionItemKind::FUNCTION),
        ],
        "process" => &[
            ("exec", CompletionItemKind::FUNCTION),
            ("exit", CompletionItemKind::FUNCTION),
        ],
        "channel" => &[
            ("new", CompletionItemKind::FUNCTION),
            ("send", CompletionItemKind::FUNCTION),
            ("recv", CompletionItemKind::FUNCTION),
        ],
        "collections" => &[
            ("range", CompletionItemKind::FUNCTION),
            ("reverse", CompletionItemKind::FUNCTION),
            ("contains", CompletionItemKind::FUNCTION),
            ("unique", CompletionItemKind::FUNCTION),
            ("keys", CompletionItemKind::FUNCTION),
            ("values", CompletionItemKind::FUNCTION),
            ("hasKey", CompletionItemKind::FUNCTION),
        ],
        "encoding" => &[
            ("hexEncode", CompletionItemKind::FUNCTION),
            ("hexDecode", CompletionItemKind::FUNCTION),
            ("base64Encode", CompletionItemKind::FUNCTION),
            ("base64Decode", CompletionItemKind::FUNCTION),
            ("fnv1a", CompletionItemKind::FUNCTION),
        ],
        "log" => &[
            ("info", CompletionItemKind::FUNCTION),
            ("warn", CompletionItemKind::FUNCTION),
            ("error", CompletionItemKind::FUNCTION),
            ("debug", CompletionItemKind::FUNCTION),
        ],
        "csv" => &[
            ("parseLine", CompletionItemKind::FUNCTION),
            ("stringifyRow", CompletionItemKind::FUNCTION),
        ],
        "url" => &[
            ("encode", CompletionItemKind::FUNCTION),
            ("decode", CompletionItemKind::FUNCTION),
        ],
        "crypto" => &[
            ("sha256", CompletionItemKind::FUNCTION),
            ("uuid", CompletionItemKind::FUNCTION),
        ],
        "bits" => &[
            ("and", CompletionItemKind::FUNCTION),
            ("or", CompletionItemKind::FUNCTION),
            ("xor", CompletionItemKind::FUNCTION),
            ("not", CompletionItemKind::FUNCTION),
            ("shl", CompletionItemKind::FUNCTION),
            ("shr", CompletionItemKind::FUNCTION),
            ("popcount", CompletionItemKind::FUNCTION),
        ],
        "text" => &[
            ("lines", CompletionItemKind::FUNCTION),
            ("words", CompletionItemKind::FUNCTION),
            ("capitalize", CompletionItemKind::FUNCTION),
            ("reverse", CompletionItemKind::FUNCTION),
            ("slugify", CompletionItemKind::FUNCTION),
            ("count", CompletionItemKind::FUNCTION),
            ("padLeft", CompletionItemKind::FUNCTION),
            ("padRight", CompletionItemKind::FUNCTION),
        ],
        "stats" => &[
            ("sum", CompletionItemKind::FUNCTION),
            ("mean", CompletionItemKind::FUNCTION),
            ("min", CompletionItemKind::FUNCTION),
            ("max", CompletionItemKind::FUNCTION),
            ("median", CompletionItemKind::FUNCTION),
            ("variance", CompletionItemKind::FUNCTION),
        ],
        "validate" => &[
            ("isEmail", CompletionItemKind::FUNCTION),
            ("isUrl", CompletionItemKind::FUNCTION),
            ("isNumeric", CompletionItemKind::FUNCTION),
            ("isAlpha", CompletionItemKind::FUNCTION),
            ("isHex", CompletionItemKind::FUNCTION),
            ("isEmpty", CompletionItemKind::FUNCTION),
        ],
        "ini" => &[
            ("parseEnv", CompletionItemKind::FUNCTION),
            ("stringifyEnv", CompletionItemKind::FUNCTION),
        ],
        "bytes" => &[
            ("fromString", CompletionItemKind::FUNCTION),
            ("toString", CompletionItemKind::FUNCTION),
            ("xor", CompletionItemKind::FUNCTION),
        ],
        _ => return None,
    };
    Some(
        members
            .iter()
            .map(|(name, kind)| CompletionItem {
                label: (*name).to_string(),
                kind: Some(*kind),
                ..Default::default()
            })
            .collect(),
    )
}

pub fn provide_completion(text: &str, pos: Position) -> Vec<CompletionItem> {
    if let Some(receiver) = dot_receiver_before(text, pos) {
        if let Some(stdlib_items) = stdlib_member_completions(&receiver) {
            return stdlib_items;
        }
        let mut parser = Parser::new(text);
        if let Ok(program) = parser.parse_program() {
            let mut items = Vec::new();
            for decl in &program.declarations {
                if let Decl::Class {
                    name,
                    fields,
                    primary_constructor,
                    methods,
                    ..
                } = &decl.node
                {
                    if name == &receiver {
                        for p in primary_constructor {
                            items.push(CompletionItem {
                                label: p.name.clone(),
                                kind: Some(CompletionItemKind::FIELD),
                                ..Default::default()
                            });
                        }
                        for f in fields {
                            items.push(CompletionItem {
                                label: f.name.clone(),
                                kind: Some(CompletionItemKind::FIELD),
                                ..Default::default()
                            });
                        }
                        for m in methods {
                            items.push(CompletionItem {
                                label: m.name.clone(),
                                kind: Some(CompletionItemKind::METHOD),
                                ..Default::default()
                            });
                        }
                        return items;
                    }
                }
            }
        }
    }

    let mut items = Vec::new();
    for kw in [
        "class", "extends", "implements", "var", "mut", "if", "else", "for", "while", "return",
        "match", "async", "await", "fn", "new", "this", "true", "false", "null", "type", "import",
        "export",
    ] {
        items.push(CompletionItem {
            label: kw.to_string(),
            kind: Some(CompletionItemKind::KEYWORD),
            ..Default::default()
        });
    }

    for module in [
        "math", "fs", "os", "time", "http", "json", "path", "process", "str", "channel",
        "collections", "encoding", "log", "csv", "url", "crypto", "bits", "text", "stats",
        "validate", "ini", "bytes", "print", "assert", "assertEq", "error",
    ] {
        items.push(CompletionItem {
            label: module.to_string(),
            kind: Some(CompletionItemKind::MODULE),
            ..Default::default()
        });
    }

    let mut parser = Parser::new(text);
    if let Ok(program) = parser.parse_program() {
        for decl in &program.declarations {
            match &decl.node {
                Decl::Class { name, methods, .. } => {
                    items.push(CompletionItem {
                        label: name.clone(),
                        kind: Some(CompletionItemKind::CLASS),
                        ..Default::default()
                    });
                    for m in methods {
                        items.push(CompletionItem {
                            label: m.name.clone(),
                            kind: Some(CompletionItemKind::METHOD),
                            ..Default::default()
                        });
                    }
                }
                Decl::Function(m, _) => {
                    items.push(CompletionItem {
                        label: m.name.clone(),
                        kind: Some(CompletionItemKind::FUNCTION),
                        ..Default::default()
                    });
                }
                Decl::VarDecl { name, .. } => {
                    items.push(CompletionItem {
                        label: name.clone(),
                        kind: Some(CompletionItemKind::VARIABLE),
                        ..Default::default()
                    });
                }
                Decl::TypeAlias { name, .. } => {
                    items.push(CompletionItem {
                        label: name.clone(),
                        kind: Some(CompletionItemKind::TYPE_PARAMETER),
                        ..Default::default()
                    });
                }
                Decl::Import { .. } => {}
            }
        }
    }

    items
}

fn find_var_in_stmt(stmt: &ast::Spanned<Stmt>, target: &str) -> Option<ast::Span> {
    match &stmt.node {
        Stmt::VarDecl { name, .. } if name == target => Some(stmt.span.clone()),
        Stmt::Block(stmts) => {
            for s in stmts {
                if let Some(sp) = find_var_in_stmt(s, target) {
                    return Some(sp);
                }
            }
            None
        }
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => find_var_in_stmt(then_branch, target)
            .or_else(|| else_branch.as_ref().and_then(|b| find_var_in_stmt(b, target))),
        Stmt::While { body, .. }
        | Stmt::ForIn { body, .. }
        | Stmt::ForRange { body, .. } => find_var_in_stmt(body, target),
        _ => None,
    }
}

pub fn provide_definition(text: &str, uri: Url, pos: Position) -> Option<Location> {
    let word = word_at_position(text, pos)?;
    let mut parser = Parser::new(text);
    let program = parser.parse_program().ok()?;

    let mut found_span: Option<ast::Span> = None;
    for decl in &program.declarations {
        match &decl.node {
            Decl::Class { name, methods, .. } => {
                if name == &word {
                    found_span = Some(decl.span.clone());
                    break;
                }
                for m in methods {
                    if m.name == word {
                        found_span = Some(m.body.span.clone());
                        break;
                    }
                    if let Some(sp) = find_var_in_stmt(&m.body, &word) {
                        found_span = Some(sp);
                    }
                }
            }
            Decl::Function(m, _) => {
                if m.name == word {
                    found_span = Some(decl.span.clone());
                    break;
                }
                if let Some(sp) = find_var_in_stmt(&m.body, &word) {
                    found_span = Some(sp);
                }
            }
            Decl::TypeAlias { name, .. } | Decl::VarDecl { name, .. } if name == &word => {
                found_span = Some(decl.span.clone());
                break;
            }
            _ => {}
        }
        if found_span.is_some() {
            break;
        }
    }

    found_span.map(|span| Location {
        uri,
        range: Range {
            start: byte_offset_to_position(text, span.start),
            end: byte_offset_to_position(text, span.end),
        },
    })
}
