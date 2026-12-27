use crate::builtins;
use crate::engine::{ExecutionResult, ShellState};

pub type BuiltinRunner = fn(&[String], &mut ShellState) -> (ExecutionResult, i32);

pub struct CommandInfo {
    pub name: &'static str,
    pub description: &'static str,
    pub usage: &'static str,
    pub run: BuiltinRunner,
}

pub const BUILTINS: &[CommandInfo] = &[
    builtins::alias::COMMAND_INFO,
    builtins::bg::COMMAND_INFO,
    builtins::boolean::COMMAND_INFO_FALSE,
    builtins::boolean::COMMAND_INFO_TRUE,
    builtins::cd::COMMAND_INFO_CD,
    builtins::data::json::COMMAND_INFO_DEL,
    builtins::data::json::COMMAND_INFO_FMT,
    builtins::data::json::COMMAND_INFO_GET,
    builtins::data::json::COMMAND_INFO_HAS,
    builtins::data::json::COMMAND_INFO_MERGE,
    builtins::data::json::COMMAND_INFO_SET,
    builtins::data::json::COMMAND_INFO_VALIDATE,
    builtins::cd::COMMAND_INFO_PWD,
    builtins::dirs::COMMAND_INFO_DIRS,
    builtins::dirs::COMMAND_INFO_POPD,
    builtins::dirs::COMMAND_INFO_PUSHD,
    builtins::echo::COMMAND_INFO,
    builtins::export::COMMAND_INFO,
    builtins::fg::COMMAND_INFO,
    builtins::help::COMMAND_INFO,
    builtins::history::COMMAND_INFO,
    builtins::jobs::COMMAND_INFO,
    builtins::kill_cmd::COMMAND_INFO,
    builtins::read::COMMAND_INFO,
    builtins::set::COMMAND_INFO,
    builtins::source::COMMAND_INFO_SOURCE,
    builtins::system::COMMAND_INFO_CLEAR,
    builtins::system::COMMAND_INFO_EXEC,
    builtins::system::COMMAND_INFO_EXIT,
    builtins::system::COMMAND_INFO_INFO,
    builtins::which::COMMAND_INFO,
    builtins::test_cmd::COMMAND_INFO_BRACKET,
    builtins::test_cmd::COMMAND_INFO_TEST,
    builtins::tether::COMMAND_INFO_TETHER,
    builtins::tether::COMMAND_INFO_UNTETHER,
    builtins::time::elapsed::COMMAND_INFO,
    builtins::time::now::COMMAND_INFO,
    builtins::time::sleep::COMMAND_INFO,
    builtins::type_cmd::COMMAND_INFO,
    builtins::unalias::COMMAND_INFO,
    builtins::unset::COMMAND_INFO,
    builtins::wait::COMMAND_INFO,
    builtins::declare::COMMAND_INFO_DECLARE,
    builtins::local::COMMAND_INFO_LOCAL,
    builtins::shift::COMMAND_INFO_SHIFT,
    builtins::printf::COMMAND_INFO_PRINTF,
    builtins::mapfile::COMMAND_INFO_MAPFILE,
    builtins::eval::COMMAND_INFO_EVAL,
    builtins::builtin_cmd::COMMAND_INFO_BUILTIN,
    builtins::command_cmd::COMMAND_INFO_COMMAND,
    builtins::ulimit::COMMAND_INFO_ULIMIT,
    builtins::umask::COMMAND_INFO_UMASK,
    builtins::fs::mkdir::COMMAND_INFO,
    builtins::fs::rm::COMMAND_INFO,
    builtins::fs::touch::COMMAND_INFO,
    builtins::fs::cp::COMMAND_INFO,
    builtins::fs::mv::COMMAND_INFO,
    builtins::fs::cat::COMMAND_INFO,
    builtins::fs::ls::COMMAND_INFO,
    builtins::fs::pager::COMMAND_INFO_LESS,
    builtins::fs::pager::COMMAND_INFO_MORE,
    builtins::fs::stat::COMMAND_INFO,
    builtins::fs::du::COMMAND_INFO,
    builtins::fs::df::COMMAND_INFO,
    builtins::fmt::pad::COMMAND_INFO,
    builtins::fmt::truncate::COMMAND_INFO,
    builtins::fmt::wrap::COMMAND_INFO,
    builtins::fmt::indent::COMMAND_INFO,
    builtins::fmt::num::COMMAND_INFO,
    builtins::fmt::bytes::COMMAND_INFO,
    builtins::fmt::duration::COMMAND_INFO,
    builtins::fmt::table::COMMAND_INFO,
    builtins::net::dns::COMMAND_INFO,
    builtins::net::fetch::COMMAND_INFO,
    builtins::net::http::COMMAND_INFO,
    builtins::net::ip::COMMAND_INFO,
    builtins::net::listen::COMMAND_INFO,
    builtins::net::ports::COMMAND_INFO,
    builtins::net::req::COMMAND_INFO,
    builtins::net::socket::COMMAND_INFO,
    builtins::net::tunnel::COMMAND_INFO,
    builtins::net::wfp::COMMAND_INFO,
    builtins::net::whoami::COMMAND_INFO,
    builtins::path::COMMAND_INFO_JOIN,
    builtins::path::COMMAND_INFO_BASE,
    builtins::path::COMMAND_INFO_DIR,
    builtins::path::COMMAND_INFO_EXT,
    builtins::path::COMMAND_INFO_ABS,
    builtins::path::COMMAND_INFO_REL,
    builtins::str::search::COMMAND_INFO_SEARCH,
    builtins::str::search::COMMAND_INFO_MATCH,
    builtins::str::replace::COMMAND_INFO,
    builtins::str::count::COMMAND_INFO,
    builtins::str::slice::COMMAND_INFO,
    builtins::str::split::COMMAND_INFO,
    builtins::str::join::COMMAND_INFO,
    builtins::str::trim::COMMAND_INFO,
    builtins::str::case::COMMAND_INFO,
    builtins::str::escape::COMMAND_INFO_ESCAPE,
    builtins::str::escape::COMMAND_INFO_UNESCAPE,
    builtins::str::inspect::COMMAND_INFO_LEN,
    builtins::str::inspect::COMMAND_INFO_STARTS,
    builtins::str::inspect::COMMAND_INFO_ENDS,
    builtins::str::inspect::COMMAND_INFO_CONTAINS,
];

pub fn find_command(name: &str) -> Option<&'static CommandInfo> {
    BUILTINS.iter().find(|cmd| cmd.name == name)
}

/// Network commands need process isolation so they receive normal terminal
/// signals and inherit the shell's redirection and job-control machinery.
pub fn is_process_isolated(name: &str) -> bool {
    matches!(
        name,
        "data.json.del"
            | "data.json.fmt"
            | "data.json.get"
            | "data.json.has"
            | "data.json.merge"
            | "data.json.set"
            | "data.json.validate"
            | "net.fetch"
            | "net.req"
            | "net.wfp"
            | "net.http"
            | "net.listen"
            | "net.ports"
            | "net.whoami"
            | "net.ip"
            | "net.dns"
            | "net.tunnel"
            | "net.socket"
            | "time.sleep"
    )
}

pub fn run_isolated(name: &str, args: &[String], state: &mut ShellState) -> (ExecutionResult, i32) {
    crate::engine::execute_isolated(name, args, state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleeping_builtin_is_process_isolated() {
        assert!(is_process_isolated("time.sleep"));
    }
}
