use crate::builtins::net::addr;
use crate::engine::{ExecutionResult, ShellState};
use std::io::{self, Write};
use std::net::{IpAddr, SocketAddr};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
use netstat2::{AddressFamilyFlags, ProtocolFlags, ProtocolSocketInfo};

const HEADER: &str = "PROTO\tLOCAL\tREMOTE\tSTATE\tPID\tPROCESS";

pub const COMMAND_INFO: crate::builtins::registry::CommandInfo =
    crate::builtins::registry::CommandInfo {
        name: "net.ports",
        description: "Lists TCP and UDP sockets.",
        usage: "net.ports [--proto tcp|udp|all] [--port PORT]... [-4|-6] [-l|--listen] [--no-header]\n\nList TCP and UDP sockets as tab-separated columns: PROTO, LOCAL,\nREMOTE, STATE, PID, and PROCESS. --port filters local ports and\n--listen keeps listening TCP sockets and bound UDP sockets. Process\ndetails are best-effort and may be unavailable without sufficient\npermissions.",
        run: run_ports,
    };

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProtoFilter {
    All,
    Tcp,
    Udp,
}

impl ProtoFilter {
    fn parse(value: &str) -> Result<Self, String> {
        match value.to_ascii_lowercase().as_str() {
            "all" => Ok(Self::All),
            "tcp" => Ok(Self::Tcp),
            "udp" => Ok(Self::Udp),
            _ => Err(format!("unsupported protocol: {}", value)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FamilyFilter {
    Both,
    V4,
    V6,
}

#[derive(Debug, Clone)]
struct PortsOptions {
    proto: ProtoFilter,
    ports: Vec<u16>,
    family: FamilyFilter,
    listen: bool,
    no_header: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PortRow {
    proto: &'static str,
    local_addr: IpAddr,
    local_port: u16,
    remote: Option<SocketAddr>,
    state: String,
    pids: Vec<u32>,
    processes: Vec<String>,
}

impl PortsOptions {
    fn matches(&self, row: &PortRow) -> bool {
        if self.listen && row.proto == "tcp" && row.state != "LISTEN" {
            return false;
        }
        self.ports.is_empty() || self.ports.contains(&row.local_port)
    }
}

fn parse_args(args: &[String]) -> Result<PortsOptions, String> {
    let mut proto = ProtoFilter::All;
    let mut ports = Vec::new();
    let mut family = None;
    let mut listen = false;
    let mut no_header = false;
    let mut parse_options = true;
    let mut index = 0;

    while index < args.len() {
        let argument = &args[index];
        if parse_options && argument == "--" {
            parse_options = false;
        } else if parse_options && argument == "--proto" {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err("--proto requires a value".to_string());
            };
            proto = ProtoFilter::parse(value)?;
        } else if parse_options && argument == "--port" {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err("--port requires a value".to_string());
            };
            let port = addr::parse_port(value, true)?;
            if !ports.contains(&port) {
                ports.push(port);
            }
        } else if parse_options && (argument == "-4" || argument == "--ipv4") {
            if family.replace(FamilyFilter::V4).is_some() {
                return Err("only one address family may be selected".to_string());
            }
        } else if parse_options && (argument == "-6" || argument == "--ipv6") {
            if family.replace(FamilyFilter::V6).is_some() {
                return Err("only one address family may be selected".to_string());
            }
        } else if parse_options && (argument == "-l" || argument == "--listen") {
            listen = true;
        } else if parse_options && argument == "--no-header" {
            no_header = true;
        } else if parse_options && argument.starts_with('-') {
            return Err(format!("unknown option: {}", argument));
        } else {
            return Err(format!("unexpected argument: {}", argument));
        }
        index += 1;
    }

    Ok(PortsOptions {
        proto,
        ports,
        family: family.unwrap_or(FamilyFilter::Both),
        listen,
        no_header,
    })
}

fn run_ports(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    let options = match parse_args(args) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("net.ports: {}", error);
            eprintln!("Usage: {}", COMMAND_INFO.usage);
            return (ExecutionResult::KeepRunning, 1);
        }
    };

    let rows = match collect_ports(&options) {
        Ok(rows) => rows,
        Err(error) => {
            eprintln!("net.ports: {}", error);
            return (ExecutionResult::KeepRunning, 1);
        }
    };

    let stdout = io::stdout();
    let mut writer = stdout.lock();
    match write_rows(&mut writer, &rows, !options.no_header) {
        Ok(()) => (ExecutionResult::KeepRunning, 0),
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => {
            (ExecutionResult::KeepRunning, 0)
        }
        Err(error) => {
            eprintln!("net.ports: write error: {}", error);
            (ExecutionResult::KeepRunning, 1)
        }
    }
}

fn write_rows<W: Write>(writer: &mut W, rows: &[PortRow], header: bool) -> Result<(), io::Error> {
    if header {
        writeln!(writer, "{}", HEADER)?;
    }
    for row in rows {
        writeln!(writer, "{}", format_row(row))?;
    }
    Ok(())
}

fn format_row(row: &PortRow) -> String {
    let local = SocketAddr::new(row.local_addr, row.local_port);
    let remote = row
        .remote
        .map(|address| address.to_string())
        .unwrap_or_else(|| "-".to_string());
    let pids = join_or_dash(row.pids.iter().map(u32::to_string));
    let processes = join_or_dash(row.processes.iter().map(|name| sanitize(name)));
    format!(
        "{}\t{}\t{}\t{}\t{}\t{}",
        row.proto, local, remote, row.state, pids, processes
    )
}

fn join_or_dash(values: impl Iterator<Item = String>) -> String {
    let values: Vec<String> = values.collect();
    if values.is_empty() {
        "-".to_string()
    } else {
        values.join(",")
    }
}

fn sanitize(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect()
}

fn sort_rows(rows: &mut [PortRow]) {
    rows.sort_by(|left, right| {
        left.proto
            .cmp(right.proto)
            .then(left.local_port.cmp(&right.local_port))
            .then(left.local_addr.cmp(&right.local_addr))
            .then(left.remote.cmp(&right.remote))
            .then(left.state.cmp(&right.state))
            .then(left.pids.cmp(&right.pids))
    });
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn collect_ports(options: &PortsOptions) -> Result<Vec<PortRow>, String> {
    let family = match options.family {
        FamilyFilter::Both => AddressFamilyFlags::IPV4 | AddressFamilyFlags::IPV6,
        FamilyFilter::V4 => AddressFamilyFlags::IPV4,
        FamilyFilter::V6 => AddressFamilyFlags::IPV6,
    };
    let protocol = match options.proto {
        ProtoFilter::All => ProtocolFlags::TCP | ProtocolFlags::UDP,
        ProtoFilter::Tcp => ProtocolFlags::TCP,
        ProtoFilter::Udp => ProtocolFlags::UDP,
    };

    let sockets = netstat2::iterate_sockets_info(family, protocol)
        .map_err(|error| format!("cannot list sockets: {}", error))?;
    let mut rows = Vec::new();
    let mut skipped = 0;
    let mut first_error = None;

    for socket in sockets {
        let socket = match socket {
            Ok(socket) => socket,
            Err(error) => {
                skipped += 1;
                first_error.get_or_insert_with(|| error.to_string());
                continue;
            }
        };
        let row = match socket.protocol_socket_info {
            ProtocolSocketInfo::Tcp(tcp) => PortRow {
                proto: "tcp",
                local_addr: tcp.local_addr,
                local_port: tcp.local_port,
                remote: (tcp.remote_port != 0)
                    .then_some(SocketAddr::new(tcp.remote_addr, tcp.remote_port)),
                state: tcp.state.to_string(),
                pids: socket.associated_pids,
                processes: Vec::new(),
            },
            ProtocolSocketInfo::Udp(udp) => PortRow {
                proto: "udp",
                local_addr: udp.local_addr,
                local_port: udp.local_port,
                remote: None,
                state: "UNCONN".to_string(),
                pids: socket.associated_pids,
                processes: Vec::new(),
            },
        };
        if options.matches(&row) {
            rows.push(row);
        }
    }

    if rows.is_empty() && skipped > 0 {
        return Err(format!(
            "cannot read any sockets: {}",
            first_error.unwrap_or_else(|| "unknown error".to_string())
        ));
    }
    if skipped > 0 {
        eprintln!("net.ports: skipped {} unreadable socket(s)", skipped);
    }

    attach_processes(&mut rows);
    sort_rows(&mut rows);
    Ok(rows)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn collect_ports(_options: &PortsOptions) -> Result<Vec<PortRow>, String> {
    Err("net.ports is not supported on this platform".to_string())
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn attach_processes(rows: &mut [PortRow]) {
    let mut pids: Vec<u32> = rows
        .iter()
        .flat_map(|row| row.pids.iter().copied())
        .filter(|pid| *pid != 0)
        .collect();
    pids.sort_unstable();
    pids.dedup();
    if pids.is_empty() {
        return;
    }

    let system_pids: Vec<Pid> = pids.iter().map(|pid| Pid::from_u32(*pid)).collect();
    let Ok(mut system) = System::new() else {
        return;
    };
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&system_pids),
        false,
        ProcessRefreshKind::nothing(),
    );

    for row in rows {
        let mut processes: Vec<String> = row
            .pids
            .iter()
            .filter(|pid| **pid != 0)
            .filter_map(|pid| {
                system
                    .process(Pid::from_u32(*pid))
                    .map(|process| process.name().to_string_lossy().into_owned())
            })
            .collect();
        processes.sort();
        processes.dedup();
        row.processes = processes;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(args: &[&str]) -> Result<PortsOptions, String> {
        parse_args(
            &args
                .iter()
                .map(|argument| argument.to_string())
                .collect::<Vec<_>>(),
        )
    }

    fn row(
        proto: &'static str,
        local_addr: &str,
        local_port: u16,
        remote: Option<&str>,
        state: &str,
    ) -> PortRow {
        PortRow {
            proto,
            local_addr: local_addr.parse().expect("local address"),
            local_port,
            remote: remote.map(|address| address.parse().expect("remote address")),
            state: state.to_string(),
            pids: Vec::new(),
            processes: Vec::new(),
        }
    }

    #[test]
    fn parses_protocol_port_family_and_listen_filters() {
        let parsed = options(&[
            "--proto",
            "TCP",
            "--port",
            "8000",
            "--port",
            "8000",
            "-4",
            "--listen",
            "--no-header",
        ])
        .expect("parse");
        assert_eq!(parsed.proto, ProtoFilter::Tcp);
        assert_eq!(parsed.ports, vec![8000]);
        assert_eq!(parsed.family, FamilyFilter::V4);
        assert!(parsed.listen);
        assert!(parsed.no_header);
    }

    #[test]
    fn rejects_invalid_options() {
        for args in [
            vec!["--proto", "sctp"],
            vec!["--port", "65536"],
            vec!["--port", "http"],
            vec!["-4", "-6"],
            vec!["--unknown"],
            vec!["unexpected"],
        ] {
            assert!(options(&args).is_err(), "accepted {args:?}");
        }
    }

    #[test]
    fn formats_ipv4_ipv6_and_missing_fields() {
        let mut tcp = row("tcp", "::1", 8080, Some("[::1]:443"), "ESTABLISHED");
        tcp.pids = vec![42];
        tcp.processes = vec!["cerf".to_string()];
        assert_eq!(
            format_row(&tcp),
            "tcp\t[::1]:8080\t[::1]:443\tESTABLISHED\t42\tcerf"
        );

        let udp = row("udp", "0.0.0.0", 5353, None, "UNCONN");
        assert_eq!(format_row(&udp), "udp\t0.0.0.0:5353\t-\tUNCONN\t-\t-");
    }

    #[test]
    fn filters_local_ports_and_tcp_listeners() {
        let mut parsed = options(&["--port", "8000", "--listen"]).expect("parse");
        assert!(parsed.matches(&row("tcp", "127.0.0.1", 8000, None, "LISTEN")));
        assert!(!parsed.matches(&row("tcp", "127.0.0.1", 8001, None, "LISTEN")));
        assert!(!parsed.matches(&row(
            "tcp",
            "127.0.0.1",
            8000,
            Some("127.0.0.1:5000"),
            "ESTABLISHED"
        )));
        assert!(parsed.matches(&row("udp", "0.0.0.0", 8000, None, "UNCONN")));

        parsed.listen = false;
        parsed.ports.clear();
        assert!(parsed.matches(&row(
            "tcp",
            "127.0.0.1",
            9000,
            Some("127.0.0.1:5000"),
            "ESTABLISHED"
        )));
    }

    #[test]
    fn sorts_by_protocol_port_and_address() {
        let mut rows = vec![
            row("udp", "0.0.0.0", 80, None, "UNCONN"),
            row("tcp", "127.0.0.1", 443, None, "LISTEN"),
            row("tcp", "::1", 443, None, "LISTEN"),
            row("tcp", "127.0.0.1", 80, None, "LISTEN"),
        ];
        sort_rows(&mut rows);
        let formatted: Vec<String> = rows.iter().map(format_row).collect();
        assert_eq!(
            formatted,
            vec![
                "tcp\t127.0.0.1:80\t-\tLISTEN\t-\t-",
                "tcp\t127.0.0.1:443\t-\tLISTEN\t-\t-",
                "tcp\t[::1]:443\t-\tLISTEN\t-\t-",
                "udp\t0.0.0.0:80\t-\tUNCONN\t-\t-",
            ]
        );
    }

    #[test]
    fn writes_header_and_rows() {
        let rows = vec![row("tcp", "127.0.0.1", 8000, None, "LISTEN")];
        let mut output = Vec::new();
        write_rows(&mut output, &rows, true).expect("write");
        assert_eq!(
            String::from_utf8(output).expect("utf8"),
            "PROTO\tLOCAL\tREMOTE\tSTATE\tPID\tPROCESS\ntcp\t127.0.0.1:8000\t-\tLISTEN\t-\t-\n"
        );

        let mut output = Vec::new();
        write_rows(&mut output, &rows, false).expect("write");
        assert_eq!(
            String::from_utf8(output).expect("utf8"),
            "tcp\t127.0.0.1:8000\t-\tLISTEN\t-\t-\n"
        );
    }

    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    #[test]
    fn finds_a_local_listener() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind listener");
        let port = listener.local_addr().expect("listener address").port();
        let parsed =
            options(&["--proto", "tcp", "--port", &port.to_string(), "--listen"]).expect("parse");
        let rows = collect_ports(&parsed).expect("collect sockets");
        assert!(
            rows.iter()
                .any(|row| row.proto == "tcp" && row.local_port == port && row.state == "LISTEN"),
            "listener on {port} was not found: {rows:?}"
        );
    }

    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    #[test]
    fn finds_a_local_udp_socket() {
        let socket = std::net::UdpSocket::bind("127.0.0.1:0").expect("bind socket");
        let port = socket.local_addr().expect("socket address").port();
        let parsed = options(&["--proto", "udp", "--port", &port.to_string()]).expect("parse");
        let rows = collect_ports(&parsed).expect("collect sockets");
        assert!(
            rows.iter()
                .any(|row| row.proto == "udp" && row.local_port == port),
            "UDP socket on {port} was not found: {rows:?}"
        );
    }
}
