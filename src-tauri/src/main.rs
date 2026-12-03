// Hide the console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Claude Code launches this same binary as routee's MCP server.
    if std::env::args().nth(1).as_deref() == Some("mcp-serve") {
        routee_lib::mcp_server::run_stdio();
        return;
    }
    routee_lib::run()
}
