// TLS client codec backed by rustls + Mozilla root certificates (webpki-roots), matching the
// buffer-to-buffer BIO codec interface of cmodules/openssl.c for modules/ssl.tl.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::io::{ErrorKind, Read, Write};
use std::sync::{Arc, OnceLock};

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore};

use crate::args::Args;
use crate::heap::{gc, Gc};
use crate::value::Value;
use crate::vm::{downcast_opaque, Flow, Opaque, Vm};

use super::kinds::Buffer;

fn client_config() -> Arc<ClientConfig> {
    static CONFIG: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            #[allow(deprecated)]
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let cfg = ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .expect("rustls protocol versions")
                .with_root_certificates(roots)
                .with_no_client_auth();
            Arc::new(cfg)
        })
        .clone()
}

pub struct TlsCodec {
    conn: RefCell<ClientConnection>,
    rbuf: Gc<Buffer>,
    wbuf: Gc<Buffer>,
    rbuf_val: Value,
    wbuf_val: Value,
    eof: Cell<bool>,
    pending_in: RefCell<Vec<u8>>,
}

impl Opaque for TlsCodec {
    fn kind_name(&self) -> &'static str {
        "SSL"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn to_text(&self, _v: &Value) -> String {
        "<SSL>".into()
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
        let incoming = self.rbuf.take(self.rbuf.size());
        let mut buf = std::mem::take(&mut *self.pending_in.borrow_mut());
        buf.extend_from_slice(&incoming);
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
            let mut slice = buf.as_slice();
            while !slice.is_empty() {
                let n = match conn.read_tls(&mut slice) {
                    Ok(0) => break,
                    Ok(n) => n,
                    // if no plaintext buffer was provided (e.g. during write), stop feeding once full
                    Err(e) if into.is_none() && e.to_string().contains("buffer full") => break,
                    Err(e) => return Err(format!("tls read: {}", e)),
                };
                let _ = n;
                conn.process_new_packets().map_err(|e| format!("tls error: {}", e))?;
                drain_plain(&mut conn, &mut into, &mut total, &mut tmp)?;
            }
            if !slice.is_empty() {
                *self.pending_in.borrow_mut() = slice.to_vec();
            }
        }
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

/// openssl.newCodec(host): create a TLS client codec for SNI/verification against host
pub fn new_codec(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let host = match args.get(0) {
        Some(Value::Str(s)) => s.as_str().to_string(),
        _ => return vm.fail("openssl.newCodec: expected a host String"),
    };
    let server_name = match ServerName::try_from(host) {
        Ok(n) => n,
        Err(_) => return vm.fail("openssl.newCodec: invalid server host name"),
    };
    let conn = match ClientConnection::new(client_config(), server_name) {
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
/// more ciphertext must be read from the underlying stream to continue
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
    let data = from.take(from.size());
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
