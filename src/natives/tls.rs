// TLS client codec backed by rustls + Mozilla root certificates (webpki-roots): the
// buffer-to-buffer codec interface modules/ssl.tl uses.

use std::cell::{Cell, RefCell};
use std::io::{ErrorKind, Read, Write};
use std::sync::{Arc, OnceLock};

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, ClientConnection, RootCertStore};

use crate::args::Args;
use crate::heap::{gc, Gc};
use crate::value::Value;
use crate::vm::{downcast_opaque, Flow, Opaque, Vm};

use super::kinds::Buffer;

fn client_config() -> Arc<ClientConfig> {
    static CONFIG: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    CONFIG.get_or_init(|| config_with(public_roots())).clone()
}

fn public_roots() -> RootCertStore {
    RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned())
}

fn config_with(roots: RootCertStore) -> Arc<ClientConfig> {
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("rustls protocol versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
    Arc::new(cfg)
}

/// a config that trusts the certificates in pem too, besides the public ones
fn trusting_config(pem: &[u8]) -> Result<Arc<ClientConfig>, String> {
    let mut roots = public_roots();
    let mut found = false;
    for cert in CertificateDer::pem_slice_iter(pem) {
        let cert = cert.map_err(|e| format!("trust: cannot read the certificate: {}", e))?;
        roots.add(cert).map_err(|e| format!("trust: cannot use the certificate: {}", e))?;
        found = true;
    }
    if !found {
        return Err("trust: expected the text of a certificate, starting with -----BEGIN CERTIFICATE-----".into());
    }
    Ok(config_with(roots))
}

const MAX_PENDING_IN: usize = 4 * 1024 * 1024;

/// how much ssl.write encrypts in one call; rustls holds at most 64 KB that was not taken out yet, and refuses the rest
const WRITE_PIECE: usize = 32 * 1024;

pub struct TlsCodec {
    conn: RefCell<ClientConnection>,
    rbuf: Gc<Buffer>,
    wbuf: Gc<Buffer>,
    rbuf_val: Value,
    wbuf_val: Value,
    eof: Cell<bool>,
    pending_in: RefCell<Vec<u8>>,
    pending_pos: Cell<usize>,
    lock: crate::task::Lock,
}

impl Opaque for TlsCodec {
    fn kind_name(&self) -> &'static str {
        "SSL"
    }
    fn to_text(&self, _v: &Value) -> String {
        "<SSL>".into()
    }
    fn lock(&self) -> Option<&crate::task::Lock> {
        Some(&self.lock)
    }
}

impl crate::heap::Trace for TlsCodec {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.gc(&self.rbuf);
        t.gc(&self.wbuf);
        t.value(&self.rbuf_val);
        t.value(&self.wbuf_val);
    }
}

impl TlsCodec {
    fn drain_outgoing(&self) -> Result<(), String> {
        let mut conn = self.conn.borrow_mut();
        let mut out = Vec::new();
        while conn.wants_write() {
            conn.write_tls(&mut out).map_err(|e| format!("tls write: {}", e))?;
        }
        if !out.is_empty() {
            self.wbuf.write(&out);
        }
        Ok(())
    }

    fn feed_incoming(&self, mut into: Option<&Gc<Buffer>>) -> Result<usize, String> {
        let mut pending = self.pending_in.borrow_mut();
        let mut pos = self.pending_pos.get();
        let incoming_len = self.rbuf.size();
        if (pending.len() - pos).saturating_add(incoming_len) > MAX_PENDING_IN {
            return Err("tls read: incoming buffer limit exceeded".into());
        }
        if incoming_len > 0 {
            if pos == pending.len() {
                pending.clear();
                pos = 0;
            }
            let incoming = self.rbuf.take(incoming_len);
            pending.extend_from_slice(&incoming);
        }
        let mut total = 0usize;
        let mut tmp = [0u8; 16 * 1024];
        {
            let mut conn = self.conn.borrow_mut();
            let drain_plain = |conn: &mut ClientConnection, into: &mut Option<&Gc<Buffer>>, total: &mut usize, tmp: &mut [u8]| -> Result<(), String> {
                let Some(dest) = into.as_ref() else { return Ok(()) };
                loop {
                    match conn.reader().read(tmp) {
                        Ok(0) => {
                            self.eof.set(true);
                            break;
                        }
                        Ok(n) => {
                            dest.write(&tmp[..n]);
                            *total += n;
                        }
                        Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                        Err(e) if e.kind() == ErrorKind::UnexpectedEof => {
                            self.eof.set(true);
                            break;
                        }
                        Err(e) => return Err(format!("tls read: {}", e)),
                    }
                }
                Ok(())
            };
            drain_plain(&mut conn, &mut into, &mut total, &mut tmp)?;
            while pos < pending.len() {
                let mut slice = &pending[pos..];
                let before = slice.len();
                match conn.read_tls(&mut slice) {
                    Ok(0) => break,
                    Ok(_) => {
                        pos += before - slice.len();
                    }
                    // if no plaintext buffer was provided (e.g. during write), stop feeding once full
                    Err(e) if into.is_none() && e.to_string().contains("buffer full") => break,
                    Err(e) => {
                        self.pending_pos.set(pos);
                        return Err(format!("tls read: {}", e));
                    }
                }
                if let Err(e) = conn.process_new_packets() {
                    self.pending_pos.set(pos);
                    return Err(format!("tls error: {}", e));
                }
                if let Err(e) = drain_plain(&mut conn, &mut into, &mut total, &mut tmp) {
                    self.pending_pos.set(pos);
                    return Err(e);
                }
            }
        }
        if pos == pending.len() {
            pending.clear();
            pos = 0;
        } else if pos >= 64 * 1024 && pos >= pending.len() / 2 {
            pending.drain(..pos);
            pos = 0;
        }
        self.pending_pos.set(pos);
        drop(pending);
        self.drain_outgoing()?;
        Ok(total)
    }
}

pub fn install(vm: &mut Vm) {
    super::kinds::install_kind(
        vm,
        "SSL",
        &[
            ("rbuf", Some(ssl_rbuf)),
            ("wbuf", Some(ssl_wbuf)),
            ("read", Some(ssl_read)),
            ("write", Some(ssl_write)),
            ("close", Some(ssl_close)),
        ],
    );
}

/// openssl.newCodec(host, trust): create a TLS client codec for SNI/verification against host; trust is null or the
/// text (pem) of certificates to trust besides the public ones
pub fn new_codec(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let host = match args.get(0) {
        Some(Value::Str(s)) => s.as_str().to_string(),
        _ => return vm.fail("openssl.newCodec: expected a host String"),
    };
    let server_name = match ServerName::try_from(host) {
        Ok(n) => n,
        Err(_) => return vm.fail("openssl.newCodec: invalid server host name"),
    };
    let config = match args.get(1) {
        None | Some(Value::Null) => client_config(),
        Some(Value::Str(s)) => match trusting_config(s.as_str().as_bytes()) {
            Ok(c) => c,
            Err(e) => return vm.fail(e),
        },
        _ => return vm.fail("trust: expected the text of a certificate, a String"),
    };
    let conn = match ClientConnection::new(config, server_name) {
        Ok(c) => c,
        Err(e) => return vm.fail(format!("openssl.newCodec: {}", e)),
    };
    let rbuf = gc(Buffer::from_bytes(vec![]));
    let wbuf = gc(Buffer::from_bytes(vec![]));
    let rbuf_val = Value::Opaque(rbuf.clone().into_opaque());
    let wbuf_val = Value::Opaque(wbuf.clone().into_opaque());
    let codec = TlsCodec {
        conn: RefCell::new(conn),
        rbuf,
        wbuf,
        rbuf_val,
        wbuf_val,
        eof: Cell::new(false),
        pending_in: RefCell::new(vec![]),
        pending_pos: Cell::new(0),
        lock: crate::task::Lock::default(),
    };
    if let Err(e) = codec.drain_outgoing() {
        return vm.fail(e);
    }
    Value::Opaque(crate::heap::gc_opaque(codec)).into()
}

fn ssl_of(v: Option<&Value>) -> Option<Gc<TlsCodec>> {
    match v? {
        Value::Opaque(o) => downcast_opaque::<TlsCodec>(o),
        _ => None,
    }
}

fn buf_of(v: Option<&Value>) -> Option<Gc<Buffer>> {
    match v? {
        Value::Opaque(o) => downcast_opaque::<Buffer>(o),
        _ => None,
    }
}

fn ssl_rbuf(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match ssl_of(args.this()) {
        Some(s) => s.rbuf_val.clone().into(),
        None => vm.fail("expected an SSL"),
    }
}

fn ssl_wbuf(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match ssl_of(args.this()) {
        Some(s) => s.wbuf_val.clone().into(),
        None => vm.fail("expected an SSL"),
    }
}

/// ssl.read(intoBuf): decrypt available plaintext into intoBuf; returns bytes read, 0 if more
/// ciphertext is needed, or null on clean TLS EOF
fn ssl_read(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(s) = ssl_of(args.this()) else { return vm.fail("expected an SSL") };
    let Some(into) = buf_of(args.get(0)) else { return vm.fail("expected a Buffer") };
    let total = match s.feed_incoming(Some(&into)) {
        Ok(n) => n,
        Err(e) => return vm.fail(e),
    };
    if total == 0 && s.eof.get() {
        return Value::Null.into();
    }
    Value::Int(total as i64).into()
}

/// ssl.write(fromBuf): drive handshake and encrypt bytes from fromBuf into wbuf; returns true if
/// more ciphertext must be read from the underlying stream to continue. It takes at most WRITE_PIECE bytes, so the
/// caller sends wbuf and calls again until fromBuf is empty
fn ssl_write(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(s) = ssl_of(args.this()) else { return vm.fail("expected an SSL") };
    let Some(from) = buf_of(args.get(0)) else { return vm.fail("expected a Buffer") };
    if let Err(e) = s.feed_incoming(None) {
        return vm.fail(e);
    }
    let handshaking = s.conn.borrow().is_handshaking();
    if handshaking {
        if let Err(e) = s.drain_outgoing() {
            return vm.fail(e);
        }
        let need_read = s.conn.borrow().wants_read();
        return Value::Bool(need_read).into();
    }
    let data = from.take(WRITE_PIECE);
    if !data.is_empty() {
        let mut conn = s.conn.borrow_mut();
        if let Err(e) = conn.writer().write_all(&data).and_then(|()| conn.writer().flush()) {
            return vm.fail(format!("tls write: {}", e));
        }
    }
    if let Err(e) = s.drain_outgoing() {
        return vm.fail(e);
    }
    Value::Bool(false).into()
}

fn ssl_close(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(s) = ssl_of(args.this()) else { return vm.fail("expected an SSL") };
    s.conn.borrow_mut().send_close_notify();
    let _ = s.drain_outgoing();
    Value::Null.into()
}

/// lock-free close helper for ssl.Stream.close: sends close_notify and returns wbuf only if no
/// other task currently holds the SSL lock, so close() never deadlocks behind a stalled read/write
pub fn ssl_try_close(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(s) = ssl_of(args.get(0)) else { return vm.fail("expected an SSL") };
    if s.lock.is_free() || s.lock.owned_by(&vm.task) {
        s.conn.borrow_mut().send_close_notify();
        let _ = s.drain_outgoing();
        return s.wbuf_val.clone().into();
    }
    Value::Null.into()
}
