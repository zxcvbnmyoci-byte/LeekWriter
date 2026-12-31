#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if std::env::args().any(|arg| arg == "--mcp-stdio") {
        let code = leekwriter_lib::mcp::stdio::run_stdio_bridge();
        std::process::exit(code);
    }
    leekwriter_lib::run();
}
