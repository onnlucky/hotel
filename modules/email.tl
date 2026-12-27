#. module: send email with the `mail` program of this computer

hasCtrl = s -> s.find("\r") or s.find("\n") or s.find(0.toChar)

checkSubject = s ->
    s = toString(s)
    if hasCtrl(s): Error("invalid email subject: control character not allowed").throw
    return s

checkAddr = a ->
    a = toString(a).trim
    if a.size == 0 or a.startsWith("-") or hasCtrl(a):
        Error("invalid email address: $a").throw
    return a

addrList = as ->
    { not as or as == "" }: []
    { isString(as)       }: [checkAddr(as)]
    {                    }: as.map(checkAddr)

addrOpt = as, opt ->
    xs = addrList(as)
    { xs.size == 0 }: []
    {              }: [opt, xs.join(",")]

#. send(subject, body, to, from, cc, bcc): send an email; throws if that fails
#. [to] [cc] [bcc] the address, or a list of them, of the receiver, of who gets a copy, and a hidden copy
send = subject, body, to(=null), from(=null) ->
    subject = checkSubject(subject)
    to = addrList(to)
    if to.size == 0: Error("require at least a 'to' address").throw
    from = addrOpt(from, "-r")
    cc = addrOpt(args.get("cc", null), "-c")
    bcc = addrOpt(args.get("bcc", null), "-b")

    cmd = ["mail", "-s", subject] + cc + bcc + from + ["--"] + to
    child = _io_launch("/tmp", cmd, true, true, false, true, null, false)
    # it can say something before it has read all
    writing = !(s = io.Stream.new(child.in); s.write(body); s.close; null)
    output = io.Stream.new(child.out).readString
    status = child.wait
    # a program that fails can stop reading too, its own words say more
    failed = try((writing.value; null), "not all of it was read")
    if status != 0 or failed: Error("sending email failed: $(output or failed)").throw

{{ send }}

