# upload.tl url certificate: posts bodies of several sizes, prints what the server says about each
url, pem = args[1], args[2]
trust = io.File(pem).readString
[0, 10, 65_000, 65_540, 1_000_000, 5_000_000].each: n -> print http.post(url, "0123456789".times(n // 10), trust=trust)
null
