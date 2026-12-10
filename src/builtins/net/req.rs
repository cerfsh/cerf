use crate::builtins::net::output::{self, OutputError};
use crate::builtins::net::{addr, client, runtime};
use crate::engine::path::expand_home;
use crate::engine::{ExecutionResult, ShellState};
use reqwest::header::{CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue};
use reqwest::{Method, Response};
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use url::Url;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
const DEFAULT_MAX_REDIRECTS: usize = 10;
const FORM_CONTENT_TYPE: &str = "application/x-www-form-urlencoded";

pub const COMMAND_INFO: crate::builtins::registry::CommandInfo =
    crate::builtins::registry::CommandInfo {
        name: "net.req",
        description: "Sends an HTTP request.",
        usage: "net.req [OPTIONS] URL\n\nSend an HTTP request and stream the response body to standard output,\nor to PATH with -o/--output. Use -i to include the response status line\nand headers. The URL must use http or https.\n\nOptions:\n  -X, --method METHOD       Request method (default GET, or POST with data)\n  -H, --header 'NAME: VALUE' Add a request header (repeatable)\n  -d, --data TEXT           Request body (repeatable; joined with &)\n      --data-file PATH      Read the request body from PATH, or - for stdin\n  -o, --output PATH         Write output to PATH, or - for stdout\n  -i, --include             Include the status line and response headers\n  -I, --head                Send HEAD and print response headers\n      --status              Print only the numeric status code\n  -L, --location            Follow redirects\n      --max-redirs N        Maximum redirects (default 10; implies -L)\n      --timeout SECONDS     Total request timeout (default 30)\n      --connect-timeout SECONDS  Connection timeout\n  -k, --insecure            Skip TLS certificate verification\n  -u, --user USER:PASS      HTTP basic authentication\n  -f, --fail                Exit 1 for HTTP 4xx and 5xx responses",
        run: run_req,
    };

#[derive(Debug, PartialEq, Eq)]
enum BodySource {
    Data(Vec<String>),
    File(PathBuf),
}

#[derive(Debug)]
struct ReqOptions {
    url: Url,
    method: Method,
    headers: HeaderMap,
    body: Option<BodySource>,
    output: Option<PathBuf>,
    include_headers: bool,
    head_only: bool,
    status_only: bool,
    follow_redirects: bool,
    max_redirects: usize,
    timeout: Duration,
    connect_timeout: Option<Duration>,
    insecure: bool,
    user: Option<(String, String)>,
    fail: bool,
}

fn parse_method(value: &str) -> Result<Method, String> {
    Method::from_bytes(value.as_bytes()).map_err(|_| format!("invalid method: {}", value))
}

fn parse_header(value: &str) -> Result<(HeaderName, HeaderValue), String> {
    let Some((name, value)) = value.split_once(':') else {
        return Err(format!(
            "invalid header (expected 'Name: value'): {}",
            value
        ));
    };
    let name = name.trim();
    if name.is_empty() {
        return Err("header name must not be empty".to_string());
    }
    let name = HeaderName::from_bytes(name.as_bytes())
        .map_err(|_| format!("invalid header name: {}", name))?;
    let value = HeaderValue::from_str(value.trim())
        .map_err(|_| format!("invalid header value for {}", name))?;
    Ok((name, value))
}

fn parse_user(value: &str) -> Result<(String, String), String> {
    let Some((user, password)) = value.split_once(':') else {
        return Err("--user expects USER:PASS".to_string());
    };
    if user.is_empty() {
        return Err("--user expects a non-empty user name".to_string());
    }
    Ok((user.to_string(), password.to_string()))
}

fn path_value(value: &str, option: &str) -> Result<PathBuf, String> {
    if value.is_empty() {
        return Err(format!("{} path must not be empty", option));
    }
    Ok(expand_home(value))
}

fn parse_args(args: &[String]) -> Result<ReqOptions, String> {
    let mut url = None;
    let mut method = None;
    let mut headers = HeaderMap::new();
    let mut data = None;
    let mut data_file = None;
    let mut output = None;
    let mut include_headers = false;
    let mut head_only = false;
    let mut status_only = false;
    let mut follow_redirects = false;
    let mut max_redirects = DEFAULT_MAX_REDIRECTS;
    let mut timeout = DEFAULT_TIMEOUT;
    let mut connect_timeout = None;
    let mut insecure = false;
    let mut user = None;
    let mut fail = false;
    let mut parse_options = true;
    let mut index = 0;

    while index < args.len() {
        let argument = &args[index];
        if parse_options && argument == "--" {
            parse_options = false;
        } else if parse_options && (argument == "-X" || argument == "--method") {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err("--method requires a value".to_string());
            };
            if method.replace(parse_method(value)?).is_some() {
                return Err("--method was provided more than once".to_string());
            }
        } else if parse_options && (argument == "-H" || argument == "--header") {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err("--header requires a value".to_string());
            };
            let (name, value) = parse_header(value)?;
            headers.append(name, value);
        } else if parse_options && (argument == "-d" || argument == "--data") {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err("--data requires a value".to_string());
            };
            data.get_or_insert_with(Vec::new).push(value.clone());
        } else if parse_options && argument == "--data-file" {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err("--data-file requires a path".to_string());
            };
            if data_file
                .replace(path_value(value, "--data-file")?)
                .is_some()
            {
                return Err("--data-file was provided more than once".to_string());
            }
        } else if parse_options && (argument == "-o" || argument == "--output") {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err("--output requires a path".to_string());
            };
            if output.replace(path_value(value, "--output")?).is_some() {
                return Err("--output was provided more than once".to_string());
            }
        } else if parse_options && (argument == "-i" || argument == "--include") {
            include_headers = true;
        } else if parse_options && (argument == "-I" || argument == "--head") {
            head_only = true;
        } else if parse_options && argument == "--status" {
            status_only = true;
        } else if parse_options && (argument == "-L" || argument == "--location") {
            follow_redirects = true;
        } else if parse_options && argument == "--max-redirs" {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err("--max-redirs requires a value".to_string());
            };
            max_redirects = value
                .parse()
                .map_err(|_| format!("--max-redirs expects a whole number: {}", value))?;
            follow_redirects = true;
        } else if parse_options && argument == "--timeout" {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err("--timeout requires a value".to_string());
            };
            timeout = addr::parse_seconds(value, "--timeout")?;
        } else if parse_options && argument == "--connect-timeout" {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err("--connect-timeout requires a value".to_string());
            };
            connect_timeout = Some(addr::parse_seconds(value, "--connect-timeout")?);
        } else if parse_options && (argument == "-k" || argument == "--insecure") {
            insecure = true;
        } else if parse_options && (argument == "-u" || argument == "--user") {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err("--user requires USER:PASS".to_string());
            };
            if user.replace(parse_user(value)?).is_some() {
                return Err("--user was provided more than once".to_string());
            }
        } else if parse_options && (argument == "-f" || argument == "--fail") {
            fail = true;
        } else if parse_options && argument.starts_with('-') {
            return Err(format!("unknown option: {}", argument));
        } else if url.replace(argument.clone()).is_some() {
            return Err("expected exactly one URL".to_string());
        }
        index += 1;
    }

    let Some(raw_url) = url else {
        return Err("missing URL".to_string());
    };
    let url = Url::parse(&raw_url).map_err(|_| "invalid URL".to_string())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("only http and https URLs are supported".to_string());
    }

    if data.is_some() && data_file.is_some() {
        return Err("--data and --data-file cannot be used together".to_string());
    }
    if head_only && (data.is_some() || data_file.is_some()) {
        return Err("--head cannot be combined with a request body".to_string());
    }
    if status_only && output.is_some() {
        return Err("--status cannot be combined with --output".to_string());
    }

    let body = match (data, data_file) {
        (Some(data), None) => {
            if !headers.contains_key(CONTENT_TYPE) {
                headers.insert(CONTENT_TYPE, HeaderValue::from_static(FORM_CONTENT_TYPE));
            }
            Some(BodySource::Data(data))
        }
        (None, Some(path)) => Some(BodySource::File(path)),
        (None, None) => None,
        (Some(_), Some(_)) => unreachable!("checked above"),
    };

    let method = match method {
        Some(method) => method,
        None if head_only => Method::HEAD,
        None if body.is_some() => Method::POST,
        None => Method::GET,
    };

    if head_only {
        include_headers = true;
    }

    Ok(ReqOptions {
        url,
        method,
        headers,
        body,
        output,
        include_headers,
        head_only,
        status_only,
        follow_redirects,
        max_redirects,
        timeout,
        connect_timeout,
        insecure,
        user,
        fail,
    })
}

fn run_req(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    let options = match parse_args(args) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("net.req: {}", error);
            eprintln!("Usage: {}", COMMAND_INFO.usage);
            return (ExecutionResult::KeepRunning, 1);
        }
    };

    match runtime::block_on(send_request(options)) {
        Ok(()) => (ExecutionResult::KeepRunning, 0),
        Err(OutputError::BrokenPipe) => (ExecutionResult::KeepRunning, 0),
        Err(OutputError::Message(message)) => {
            eprintln!("net.req: {}", message);
            (ExecutionResult::KeepRunning, 1)
        }
    }
}

async fn send_request(options: ReqOptions) -> Result<(), OutputError> {
    let body = read_body(&options).await?;
    let mut builder =
        client::builder()
            .timeout(options.timeout)
            .redirect(if options.follow_redirects {
                reqwest::redirect::Policy::limited(options.max_redirects)
            } else {
                reqwest::redirect::Policy::none()
            });
    if let Some(connect_timeout) = options.connect_timeout {
        builder = builder.connect_timeout(connect_timeout);
    }
    if options.insecure {
        builder = builder.tls_danger_accept_invalid_certs(true);
    }
    let client = builder.build().map_err(|error| {
        OutputError::message(format!(
            "could not initialize HTTP client: {}",
            error.without_url()
        ))
    })?;

    let mut request = client.request(options.method.clone(), options.url.clone());
    for (name, value) in &options.headers {
        request = request.header(name.clone(), value.clone());
    }
    if let Some((user, password)) = &options.user {
        request = request.basic_auth(user, Some(password));
    }
    if let Some(body) = body {
        request = request.body(body);
    }

    let mut response = request.send().await.map_err(|error| {
        if error.is_timeout() {
            OutputError::message(format!(
                "request timed out after {} seconds",
                options.timeout.as_secs()
            ))
        } else {
            OutputError::message(format!("request failed: {}", error.without_url()))
        }
    })?;

    if options.fail && response.status().as_u16() >= 400 {
        return Err(OutputError::message(format!(
            "request failed with status {}",
            response.status()
        )));
    }

    if options.status_only {
        let mut stdout = tokio::io::stdout();
        stdout
            .write_all(format!("{}\n", response.status().as_u16()).as_bytes())
            .await?;
        stdout.flush().await?;
        return Ok(());
    }

    let prefix = if options.include_headers {
        response_head(&response)
    } else {
        Vec::new()
    };
    output::write_response(
        &mut response,
        options.output.as_deref(),
        &prefix,
        !options.head_only,
        options.timeout,
    )
    .await
}

async fn read_body(options: &ReqOptions) -> Result<Option<Vec<u8>>, OutputError> {
    match &options.body {
        Some(BodySource::Data(parts)) => Ok(Some(parts.join("&").into_bytes())),
        Some(BodySource::File(path)) if path.as_os_str() == "-" => {
            let mut body = Vec::new();
            tokio::io::stdin()
                .read_to_end(&mut body)
                .await
                .map_err(|error| {
                    OutputError::message(format!("cannot read standard input: {}", error))
                })?;
            Ok(Some(body))
        }
        Some(BodySource::File(path)) => tokio::fs::read(path).await.map(Some).map_err(|error| {
            OutputError::message(format!("cannot read {}: {}", path.display(), error))
        }),
        None => Ok(None),
    }
}

fn response_head(response: &Response) -> Vec<u8> {
    let status = response.status();
    let mut head = format!("{:?} {}", response.version(), status.as_u16());
    if let Some(reason) = status.canonical_reason() {
        head.push(' ');
        head.push_str(reason);
    }
    head.push('\n');

    let mut headers: Vec<(&str, &[u8])> = response
        .headers()
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_bytes()))
        .collect();
    headers.sort_by_key(|(name, _)| *name);

    let mut bytes = head.into_bytes();
    for (name, value) in headers {
        bytes.extend_from_slice(name.as_bytes());
        bytes.extend_from_slice(b": ");
        bytes.extend_from_slice(value);
        bytes.push(b'\n');
    }
    bytes.push(b'\n');
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::SocketAddr;
    use tempfile::tempdir;
    use tokio::net::TcpListener;

    #[test]
    fn parses_method_headers_and_body() {
        let options = parse_args(&[
            "-X".to_string(),
            "PUT".to_string(),
            "-H".to_string(),
            "X-Test: yes".to_string(),
            "-H".to_string(),
            "X-Test: again".to_string(),
            "-d".to_string(),
            "a=1".to_string(),
            "-d".to_string(),
            "b=2".to_string(),
            "https://example.com/items".to_string(),
        ])
        .expect("parse");

        assert_eq!(options.method, Method::PUT);
        assert_eq!(options.headers.get_all("x-test").iter().count(), 2);
        assert_eq!(
            options.body,
            Some(BodySource::Data(vec!["a=1".to_string(), "b=2".to_string()]))
        );
        assert_eq!(
            options.headers.get(CONTENT_TYPE),
            Some(&HeaderValue::from_static(FORM_CONTENT_TYPE))
        );
    }

    #[test]
    fn infers_methods_and_head() {
        let get = parse_args(&["https://example.com".to_string()]).expect("parse");
        assert_eq!(get.method, Method::GET);

        let post = parse_args(&[
            "-d".to_string(),
            "body".to_string(),
            "https://example.com".to_string(),
        ])
        .expect("parse");
        assert_eq!(post.method, Method::POST);

        let head =
            parse_args(&["--head".to_string(), "https://example.com".to_string()]).expect("parse");
        assert_eq!(head.method, Method::HEAD);
        assert!(head.head_only);
        assert!(head.include_headers);

        let explicit = parse_args(&[
            "-X".to_string(),
            "DELETE".to_string(),
            "https://example.com".to_string(),
        ])
        .expect("parse");
        assert_eq!(explicit.method, Method::DELETE);
    }

    #[test]
    fn parses_redirect_timeout_and_auth_options() {
        let options = parse_args(&[
            "-L".to_string(),
            "--max-redirs".to_string(),
            "3".to_string(),
            "--timeout".to_string(),
            "5".to_string(),
            "--connect-timeout".to_string(),
            "2".to_string(),
            "-k".to_string(),
            "-u".to_string(),
            "user:pass:word".to_string(),
            "-f".to_string(),
            "https://example.com".to_string(),
        ])
        .expect("parse");

        assert!(options.follow_redirects);
        assert_eq!(options.max_redirects, 3);
        assert_eq!(options.timeout, Duration::from_secs(5));
        assert_eq!(options.connect_timeout, Some(Duration::from_secs(2)));
        assert!(options.insecure);
        assert!(options.fail);
        assert_eq!(
            options.user,
            Some(("user".to_string(), "pass:word".to_string()))
        );
    }

    #[test]
    fn rejects_invalid_combinations_and_values() {
        for args in [
            vec!["file:///etc/passwd".to_string()],
            vec!["--insecure".to_string()],
            vec!["-H".to_string(), "no-colon".to_string()],
            vec!["-H".to_string(), ": value".to_string()],
            vec!["-X".to_string(), "bad method".to_string()],
            vec![
                "-d".to_string(),
                "a".to_string(),
                "--data-file".to_string(),
                "body".to_string(),
                "https://example.com".to_string(),
            ],
            vec![
                "--head".to_string(),
                "-d".to_string(),
                "a".to_string(),
                "https://example.com".to_string(),
            ],
            vec![
                "--status".to_string(),
                "-o".to_string(),
                "out".to_string(),
                "https://example.com".to_string(),
            ],
            vec!["-u".to_string(), "user".to_string()],
            vec![
                "--max-redirs".to_string(),
                "many".to_string(),
                "https://example.com".to_string(),
            ],
            vec![
                "--timeout".to_string(),
                "0".to_string(),
                "https://example.com".to_string(),
            ],
            vec![
                "https://example.com".to_string(),
                "https://example.org".to_string(),
            ],
        ] {
            assert!(parse_args(&args).is_err(), "accepted {args:?}");
        }
    }

    async fn serve_once(
        status: &str,
        headers: &[(&str, &str)],
        body: &[u8],
        received: tokio::sync::oneshot::Sender<String>,
    ) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind server");
        let address = listener.local_addr().expect("server address");
        let mut response = format!("HTTP/1.1 {status}\r\nConnection: close\r\n");
        for (name, value) in headers {
            response.push_str(&format!("{}: {}\r\n", name, value));
        }
        response.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
        let response = response.into_bytes();
        let body = body.to_vec();

        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("accept request");
            let mut request = Vec::new();
            let mut buffer = [0_u8; 4096];
            loop {
                let length = stream.read(&mut buffer).await.expect("read request");
                if length == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..length]);
                if let Some(headers_end) = find_headers_end(&request) {
                    let content_length = content_length(&request[..headers_end]);
                    if request.len() >= headers_end + content_length {
                        break;
                    }
                }
            }
            let _ = received.send(String::from_utf8_lossy(&request).into_owned());
            stream.write_all(&response).await.expect("write headers");
            stream.write_all(&body).await.expect("write body");
            stream.shutdown().await.expect("close response");
        });

        address
    }

    fn find_headers_end(request: &[u8]) -> Option<usize> {
        request
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .map(|position| position + 4)
    }

    fn content_length(headers: &[u8]) -> usize {
        let text = String::from_utf8_lossy(headers);
        for line in text.lines() {
            if let Some(value) = line
                .to_ascii_lowercase()
                .strip_prefix("content-length:")
                .map(str::trim)
            {
                return value.parse().unwrap_or(0);
            }
        }
        0
    }

    fn options(address: SocketAddr, output: Option<PathBuf>) -> ReqOptions {
        ReqOptions {
            url: Url::parse(&format!("http://{address}/submit")).expect("test URL"),
            method: Method::POST,
            headers: HeaderMap::new(),
            body: Some(BodySource::Data(vec!["a=1".to_string()])),
            output,
            include_headers: false,
            head_only: false,
            status_only: false,
            follow_redirects: false,
            max_redirects: DEFAULT_MAX_REDIRECTS,
            timeout: Duration::from_secs(5),
            connect_timeout: None,
            insecure: false,
            user: None,
            fail: false,
        }
    }

    #[tokio::test]
    async fn sends_post_body_and_headers() {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        let address = serve_once("200 OK", &[], b"ok", sender).await;
        let mut request = options(address, None);
        request
            .headers
            .insert("x-test", HeaderValue::from_static("yes"));

        send_request(request).await.expect("request");

        let received = receiver.await.expect("captured request");
        let lower = received.to_ascii_lowercase();
        assert!(lower.starts_with("post /submit http/1.1\r\n"), "{received}");
        assert!(lower.contains("x-test: yes\r\n"), "{received}");
        assert!(received.ends_with("a=1"), "{received}");
    }

    #[tokio::test]
    async fn includes_status_headers_and_body_in_file() {
        let directory = tempdir().expect("temporary directory");
        let path = directory.path().join("response.txt");
        let (sender, _receiver) = tokio::sync::oneshot::channel();
        let address = serve_once(
            "201 Created",
            &[("x-test", "yes"), ("content-type", "text/plain")],
            b"body",
            sender,
        )
        .await;
        let mut request = options(address, Some(path.clone()));
        request.include_headers = true;

        send_request(request).await.expect("request");

        let contents = std::fs::read_to_string(path).expect("read output");
        assert!(contents.starts_with("HTTP/1.1 201 Created\n"), "{contents}");
        assert!(contents.contains("x-test: yes\n"), "{contents}");
        assert!(contents.ends_with("\n\nbody"), "{contents}");
    }

    #[tokio::test]
    async fn redirects_are_followed_only_when_enabled() {
        let directory = tempdir().expect("temporary directory");
        let target_path = directory.path().join("target.txt");
        let (sender, _receiver) = tokio::sync::oneshot::channel();
        let target = serve_once("200 OK", &[], b"target", sender).await;
        let location = format!("http://{target}/");

        let (sender, _receiver) = tokio::sync::oneshot::channel();
        let redirect = serve_once("302 Found", &[("location", &location)], b"", sender).await;
        let mut request = options(redirect, Some(target_path.clone()));
        request.method = Method::GET;
        request.body = None;
        request.include_headers = true;
        send_request(request).await.expect("request");
        let contents = std::fs::read_to_string(&target_path).expect("read output");
        assert!(contents.starts_with("HTTP/1.1 302 Found\n"), "{contents}");

        let followed_path = directory.path().join("followed.txt");
        let (sender, _receiver) = tokio::sync::oneshot::channel();
        let redirect = serve_once("302 Found", &[("location", &location)], b"", sender).await;
        let mut request = options(redirect, Some(followed_path.clone()));
        request.method = Method::GET;
        request.body = None;
        request.include_headers = true;
        request.follow_redirects = true;
        send_request(request).await.expect("request");
        let contents = std::fs::read_to_string(followed_path).expect("read output");
        assert!(contents.starts_with("HTTP/1.1 200 OK\n"), "{contents}");
        assert!(contents.ends_with("target"), "{contents}");
    }

    #[tokio::test]
    async fn failed_response_leaves_destination_untouched() {
        let directory = tempdir().expect("temporary directory");
        let path = directory.path().join("existing.txt");
        std::fs::write(&path, b"keep").expect("seed destination");
        let (sender, _receiver) = tokio::sync::oneshot::channel();
        let address = serve_once("500 Internal Server Error", &[], b"ignored", sender).await;
        let mut request = options(address, Some(path.clone()));
        request.fail = true;

        assert!(send_request(request).await.is_err());
        assert_eq!(std::fs::read(path).expect("read output"), b"keep");
    }

    #[tokio::test]
    async fn reads_body_file() {
        let directory = tempdir().expect("temporary directory");
        let path = directory.path().join("body.bin");
        std::fs::write(&path, b"a\0b").expect("seed body");
        let (sender, receiver) = tokio::sync::oneshot::channel();
        let address = serve_once("200 OK", &[], b"ok", sender).await;
        let mut request = options(address, None);
        request.body = Some(BodySource::File(path));

        send_request(request).await.expect("request");

        let received = receiver.await.expect("captured request");
        assert!(received.as_bytes().ends_with(b"a\0b"), "{received:?}");
    }

    #[test]
    fn command_creates_its_own_runtime_context() {
        let mut state = ShellState::new();
        let (_, code) = run_req(
            &[
                "http://127.0.0.1:9/".to_string(),
                "--timeout".to_string(),
                "1".to_string(),
            ],
            &mut state,
        );
        assert_eq!(code, 1);
    }
}
