use std::error::Error;

fn main() -> Result<(), Box<dyn Error + Sync + Send>> {
    lsp::start_server()
}
