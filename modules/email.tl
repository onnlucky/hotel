#. module: send email with the `mail` program of this computer

addresses = as, opt ->
    { not as       }: []
    { isString(as) }: [opt, as]
    {              }: [opt, as.join(",")]

addresses_to = as ->
    { not as       }: []
    { isString(as) }: [as]
    {              }: [as.join(",")]

#. send(subject, body, to, from, cc, bcc): send an email; throws if that fails
#. [to] [cc] [bcc] the address, or a list of them, of the receiver, of who gets a copy, and a hidden copy
send = subject, body, to(=null), from(=null) ->
    to = addresses_to(to)
    if to.size == 0 or to.size == 1 and to[1].size == 0: Error("require at least a 'to' address").throw
    from = addresses(from, "-r")
    cc = addresses(args.get("cc", null), "-c")
    bcc = addresses(args.get("bcc", null), "-b")

    cmd = (["mail", "-s", toString(subject)] + cc + bcc + from + to).filter
    child = _io_launch("/tmp", cmd, true, true, false, true, null, false)
    s = io.Stream.new(child.in); s.write(body); s.close
    output = io.Stream.new(child.out).readString
    status = child.wait
    if status != 0: Error("sending email failed: $output").throw

{{ send }}

