# crypto on the Rust VM (see natives/crypto.rs); the expected hashes are from Python's hashlib:
# test/runspec.sh crypto

inJournal = j, block ->
    t = Task.new(journal=j)
    t.run(block)
    t.value

# run block like the live editor runs a statement: with a fresh journal, on the tape
statement = tape, block ->
    j = _journal_new()
    t = Task.new(journal=j, tape=tape)
    t.run(block)
    return t.value, j

test "hashes":
    assert crypto.md5("abc").toHex == "900150983cd24fb0d6963f7d28e17f72"
    assert crypto.sha1("abc").toHex == "a9993e364706816aba3e25717850c26c9cd0d89d"
    assert crypto.sha224("abc").toHex == "23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7"
    assert crypto.sha256("abc").toHex == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    assert crypto.sha384("abc").toHex == "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7"
    assert crypto.sha512("abc").toHex == "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
    assert crypto.md5("").toHex.startsWith("d41d8cd98f00b204")
    assert crypto.sha256("").toHex.startsWith("e3b0c44298fc1c14")
    assert isBytes(crypto.sha256("abc")) and crypto.sha256("abc").size == 32

test "what can be hashed":
    abc = crypto.sha256("abc")
    assert crypto.sha256(Bytes("abc")) == abc
    assert crypto.sha256(Bytes.mutable(97, 98, 99)) == abc
    b = Buffer.new; b.write("abc")
    assert crypto.sha256(b) == abc
    assert b.size == 0                    # a Buffer is read, as by Bytes(b)
    # a String is its utf8
    assert crypto.sha256("€ héllo").toHex == "9c528096dd2fb180a82208d1e6d19617c329dbf7804b37d7d2ffe8ab6fbc2b31"
    assert crypto.sha1("a".times(1_000_000)).toHex == "34aa973cd4c4daa4f61eeb2bdbad27316534016f"

test "a hash by name":
    assert crypto.hash("sha256", "abc") == crypto.sha256("abc")
    assert crypto.hash("SHA-256", "abc") == crypto.sha256("abc")
    assert crypto.hash("md5", "abc") == crypto.md5("abc")
    assert try(crypto.hash("sha3", "abc"), "failed") == "failed"
    assert try(crypto.sha256(300), "failed") == "failed"
    assert crypto.sha256(null) == crypto.sha256("")

test "any number of arguments, and lists":
    abc = crypto.sha256("abc")
    assert crypto.sha256("a", "bc") == abc and crypto.sha256(97, [98, ["c"]]) == abc
    assert crypto.sha256(List.mutable("a", Bytes("b")), "c") == abc
    assert crypto.sha256() == crypto.sha256("")
    assert crypto.hash("sha256", "a", 98, "c") == abc and openssl.sha1("a", "bc") == crypto.sha1("abc")
    assert crypto.hmac("sha256", ["k", 1], "a", ["bc"]) == crypto.hmac("sha256", Bytes("k", 1), "abc")
    assert crypto.Hmac("sha256", "k").add("a", ["b", 99]).digest == crypto.hmac("sha256", "k", "abc")
    b = Buffer.new("b")
    assert crypto.sha256("a", b, "c") == abc and b.size == 0
    # a null adds nothing, but is no key
    assert crypto.sha256("a", null, ["bc", null]) == abc
    assert crypto.Hash("sha256").add("ab", null).add(null).add("c").digest == abc
    assert try(crypto.hmac("sha256", null, "a"), "failed") == "failed"
    assert try(crypto.Hmac("sha256", null), "failed") == "failed"
    loop = List.mutable(1); loop.add(loop)
    assert try(crypto.sha256(loop), "failed") == "failed"
    assert try(crypto.hmac("sha256"), "failed") == "failed"

test "hmac":
    msg = "what do ya want for nothing?"
    assert crypto.hmac("md5", "Jefe", msg).toHex == "750c783e6ab0b503eaa86e310a5db738"
    assert crypto.hmac("sha1", "Jefe", msg).toHex == "effcdf6ae5eb2fa2d27416d5f184df9c259a7c79"
    assert crypto.hmac("sha256", "Jefe", msg).toHex == "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
    assert crypto.hmac("sha512", Bytes("Jefe"), msg).toHex == "164b7a7bfcf819e2e395fbe73b56e0a387bd64222e831fd610270cd7ea2505549758bf75c05a994a6d034f65f8f0e6fdcaeab1a34d4a6b4b636e070a38bce737"
    # a key longer than a block is hashed first
    assert crypto.hmac("sha256", "k".times(200), "x").toHex == "a34abd1b081e75091b5f15447fb45ea6a1a7d624c190b880750d5d0f52ca715e"

test "a Hash adds up":
    h = crypto.Hash("sha256")
    assert "$h" == "<Hash sha256 of 0 bytes>"
    assert h.add("a") == h
    h.add(Bytes("b"), "c")
    assert h.count == 3 and h.size == 32 and h.algorithm == "sha256"
    assert h.digest == crypto.sha256("abc")
    # the digest does not end it
    h.add("d")
    assert h.digest == crypto.sha256("abcd")
    assert "$h" == "<Hash sha256 of 4 bytes>"
    m = crypto.Hmac("sha256", "Jefe")
    m.add("what do ya ").add("want for nothing?")
    assert m.digest == crypto.hmac("sha256", "Jefe", "what do ya want for nothing?")
    assert m.algorithm == "hmac-sha256"
    # all of it or nothing
    assert try(h.add("e", 300), "failed") == "failed"
    assert h.count == 4

test "a Hash adds all of a stream":
    file = "/tmp/tl-spec-crypto-$(io.pid).txt"
    io.File(file).write("abc".times(100_000))
    s = io.File(file).open(readonly=true)
    h = crypto.Hash("sha1")
    assert h.addAll(s) == h
    s.close
    assert h.count == 300_000
    assert h.digest == crypto.sha1("abc".times(100_000))
    io.Path(file).unlink

test "a journal undoes adding to a Hash":
    h = crypto.Hash("sha256").add("ab")
    v1 = _mutable_version(h)
    j = _journal_new()
    inJournal(j, -> h.add("c"))
    assert h.count == 3 and _mutable_version(h) > v1
    _journal_undo(j)
    assert h.count == 2
    assert h.add("c").digest == crypto.sha256("abc")
    # a read-only journal refuses it
    assert try(inJournal(_journal_new(readonly=true), -> h.add("x")), "refused") == "refused"
    assert h.count == 3

test "random bytes":
    a = crypto.randomBytes(16)
    assert isBytes(a) and a.size == 16
    assert a != crypto.randomBytes(16)
    assert crypto.randomBytes(0).size == 0
    assert try(crypto.randomBytes(-1), "failed") == "failed"

test "random bytes are replayed from a tape":
    tape = _tape_new()
    v1, j1 = statement(tape, -> crypto.randomBytes(8))
    _journal_undo(j1)
    v2, j2 = statement(tape, -> crypto.randomBytes(8))
    assert v2 == v1
    v3, j3 = statement(tape, -> crypto.randomBytes(8))
    assert v3 != v1

test "equal":
    assert crypto.equal(Bytes("abc"), "abc")
    assert not crypto.equal(Bytes("abc"), Bytes("abd"))
    assert not crypto.equal("abc", "ab")

test "openssl.sha1 and openssl.md5":
    assert openssl.sha1("abc") == crypto.sha1("abc")
    assert openssl.md5("abc") == crypto.md5("abc")
    # the websocket handshake (http.tl), the example of RFC 6455
    assert _base64encode(openssl.sha1("dGhlIHNhbXBsZSBub25jZQ==" + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11")) == "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
