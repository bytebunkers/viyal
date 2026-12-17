#[cfg(test)]
mod tests {
    use lsp::intelligence::{provide_completion, provide_definition, provide_hover};
    use lsp_types::{Position, Url};

    #[test]
    fn test_lsp_hover_completion_and_definition() {
        let src = "int add(int a, int b) {\n    return a + b;\n}\nvoid main() {\n    var x = add(1, 2);\n}\n";
        let uri = Url::parse("file:///test.vyl").unwrap();

        // Hover over `add` on line 4 (`    var x = add(1, 2);`)
        let hover = provide_hover(
            src,
            Position {
                line: 4,
                character: 13,
            },
        )
        .expect("Expected hover info for add");
        let lsp_types::HoverContents::Markup(m) = hover.contents else {
            panic!("Expected markup");
        };
        assert!(m.value.contains("int add(int, int)"));

        // Completion includes `add`, keywords, and stdlib modules
        let items = provide_completion(
            src,
            Position {
                line: 4,
                character: 4,
            },
        );
        assert!(items.iter().any(|i| i.label == "add"));
        assert!(items.iter().any(|i| i.label == "channel"));

        // Goto definition for `add` jumps to line 0
        let loc = provide_definition(
            src,
            uri,
            Position {
                line: 4,
                character: 13,
            },
        )
        .expect("Expected definition location");
        assert_eq!(loc.range.start.line, 0);
    }
}
