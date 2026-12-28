# trust.tl url certificate: what happens with and without trusting it
url, pem = args[1], args[2]
why = &work ->
    catch: e -> return "$(e.msg)"
    work()
    "no error"
issuer = text -> if(text.find("UnknownIssuer"), "UnknownIssuer", text)
trust = io.File(pem).readString
body, res = http.get(url, trust=trust)
print "with trust:", res.status == 200
# trust is for one request, and is no reason to trust others
print "without:", issuer(why(http.get(url)))
other = io.File(pem.replace("self.pem", "ca.pem")).readString
print "another:", issuer(why(http.get(url, trust=other)))
print "no certificate:", why(http.get(url, trust="self.pem")).find("expected the text of a certificate") != null
print "broken:", why(http.get(url, trust="-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n")).startsWith("trust: cannot use")
null
