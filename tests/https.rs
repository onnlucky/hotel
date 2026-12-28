// https as a script does it, through tl, against a server here with a certificate made for it (tests/tls)

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::sync::Arc;

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};

fn file(name: &str) -> String {
    format!("{}/tests/tls/{}", env!("CARGO_MANIFEST_DIR"), name)
}

/// a server that answers a request with the size of its body, and whether that is what upload.tl sends; gives its port
fn serve(name: &str) -> u16 {
    let certs = vec![CertificateDer::from_pem_file(file(&format!("{name}.pem"))).unwrap()];
    let key = PrivateKeyDer::from_pem_file(file(&format!("{name}.key"))).unwrap();
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .unwrap();
    let config = Arc::new(config);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for sock in listener.incoming() {
            let conn = ServerConnection::new(config.clone()).unwrap();
            // a client that does not trust us ends the connection
            let _ = answer(BufReader::new(StreamOwned::new(conn, sock.unwrap())));
        }
    });
    port
}

fn answer<S: Read + Write>(mut stream: BufReader<S>) -> std::io::Result<()> {
    let mut size = 0;
    loop {
        let mut line = String::new();
        if stream.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
        if let Some(n) = line.strip_prefix("Content-Length: ") {
            size = n.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; size];
    stream.read_exact(&mut body)?;
    let good = body.iter().enumerate().all(|(i, b)| *b == b"0123456789"[i % 10]);
    let text = format!("{size} {good}");
    let stream = stream.get_mut();
    write!(stream, "HTTP/1.0 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n{text}", text.len())?;
    stream.flush()
}

fn tl(script: &str, port: u16, trust: &str) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_tl"))
        .env("TL_MODULE_PATH", concat!(env!("CARGO_MANIFEST_DIR"), "/modules"))
        .args([&file(script), &format!("https://127.0.0.1:{port}/"), &file(trust)])
        .output()
        .unwrap();
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

#[test]
fn uploads_of_any_size() {
    let sizes = [0, 10, 65_000, 65_540, 1_000_000, 5_000_000];
    let expect: String = sizes.iter().map(|n| format!("{n} true\n")).collect();
    assert_eq!(tl("upload.tl", serve("server"), "ca.pem"), expect);
}

#[test]
fn trusts_only_what_it_should() {
    // a certificate that is its own authority works too
    let text = tl("trust.tl", serve("self"), "self.pem");
    assert_eq!(text, "with trust: true\nwithout: UnknownIssuer\nanother: UnknownIssuer\nno certificate: true\nbroken: true\n");
}
