server = http.listen(null, host="127.0.0.1")
!(server.serve: r -> r.write("got $(try(r.body, "an error"))"))
c = io.Socket.open("127.0.0.1", server.port)
c.write("POST / HTTP/1.0\r\nContent-Type: text/plain\r\nContent-Length: 100\r\n\r\nab")
c.writeclose
print c.readString.split("\n")[-1]
c.close
server.close
