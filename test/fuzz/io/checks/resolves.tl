print Task.waitAll(List.fill(20000): i -> !try(io.Socket.open("localhost", 1), "x")).size
