# a Content-Length is a number, not code to run
server = http.listen(null, host="127.0.0.1")
!(server.serve: r -> r.write("got $(try(r.body, "an error"))"))
c = io.Socket.open("127.0.0.1", server.port)
c.write("POST / HTTP/1.0\r\nContent-Type: text/plain\r\nContent-Length: (io.File(\"pwned\").write(\"x\"); 2)\r\n\r\nab")
print c.readString.split("\n")[-1]
print "ran it: $(io.Path("pwned").exists)"
c.close
server.close
