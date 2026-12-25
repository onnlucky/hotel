#. module: write messages with the time and place, and how important they are: `log.info("started")`

DEFAULT_LEVEL = 7
levels = [TRACE=8,DEBUG=7,INFO=6,NOTICE=5,WARNING=4,ERROR=3,FATAL=2]

# global mutable state ...
var loglevel = DEFAULT_LEVEL
filelevels = Map.mutable

# to get and cache the hostname
# TODO use uname syscall instead, and muck with domains?
var _hostname_set = 0
var _hostname = null
hostname = ts ->
    # we cache the hostname for five minutes
    if _hostname and _hostname_set > ts - 300: return _hostname
    _hostname_set = ts
    _hostname = try(io.run("uname", "-n"), "-").trim

loggertime = ->
    x = time()
    ts = x.floor
    millis = ((x - ts) * 1000 + 1_000).round.toString[2:] # trick to format string as 001
    return strftime("%Y-%m-%dT%H:%M:%S.$millis%z", localtime(x)), ts

var facility = 16 # local0
var rfc5424 = false
var logsocket = null
sockets = { system.platform == "macosx" or system.platform == "macos" }: ["/var/run/syslog", "/dev/log", "/var/run/log"]
          {                             }: ["/dev/log", "/var/run/syslog", "/var/run/log"]

outputlog = level, levelname, as ->
    file, function, line = Task.stacktrace(2)[1]
    flevel = filelevels[file]
    tlevel = levels[Task.locals?loglevel]
    high = { tlevel and flevel }: max(tlevel, flevel)
           { tlevel            }: tlevel
           { flevel            }: flevel
           {                   }: loglevel
    if level > high: return

    msg = as.map(toString).join(" ")
    time, ts = loggertime()
    host = hostname(ts)
    app = Task.locals?procname or io.procname

    usercontext = Task.locals?logcontext
    context = { usercontext }: "[$(io.pid).$(Task.id).$(usercontext)]"
              {             }: "[$(io.pid).$(Task.id)]"

    if logsocket and rfc5424:
        pri = "<$(facility * 8 + min(7, level))>1 "
        logsocket.write pri, time, " ", host, " ", app, " ", context, " - - ", msg, " - $file:$line $function"
        return
    if logsocket:
        pri = "<$(facility * 8 + min(7, level))>"
        logsocket.write pri, app, context, ": ", msg, " - $file:$line $function"
        return
    print time, host, levelname, "$(app)$(context):", msg, "-", "$file:$line", function

opensyslog = fac, rfc ->
    var firsterror = null
    if not logsocket:
        sockets.each: sock ->
            catch: e -> firsterror = e
            logsocket = io.Socket.unix(sock, true)
            facility = fac or 16
            rfc5424 = rfc
            return
    outputlog(4, "WARNING", ["unable to open syslog socket, tried:", repr(sockets), "reason:", firsterror])

closesyslog = ->
    socket = logsocket
    logsocket = null
    socket.close if socket

levelToNumber = level ->
    levels[level] or Error("unknown level '$level'").throw

{
    #. setOutput(backend, facility): where messages go: "stdout", or "syslog" for the log of the system
    setOutput = backend, facility(=null), rfc5424(=false) ->
        { backend == "syslog" }: opensyslog(facility, rfc5424)
        {                     }: closesyslog()

    #. setGlobalLevel(level): only log messages at least this important
    #. [level] from least to most: "TRACE", "DEBUG" (at first), "INFO", "NOTICE", "WARNING", "ERROR", "FATAL"
    setGlobalLevel = level ->
        loglevel = levelToNumber(level)

    #. setLevel(level, file): like `setGlobalLevel`, but only for messages from the file this is called in
    #. [file] the path of another file to set it for
    setLevel = level ->
        n = levelToNumber(level)
        file = { args["file"] }: args["file"]
               {              }: Task.stacktrace(2)[1]
        filelevels[file] = n

    #. setTaskLevel(level): like `setGlobalLevel`, but only for messages from the current task and those it starts
    #. when the file has a level too, the one that shows most is used
    setTaskLevel = level ->
        levelToNumber(level)
        Task.setLocals(Object.set(Task.locals, {loglevel=level}))

    #. trace(*values): log the smallest details; not shown unless the level is "TRACE"
    trace = -> outputlog(8, "TRACE", args)
    #. debug(*values): log something useful when looking for a bug
    debug = -> outputlog(7, "DEBUG", args)
    #. info(*values): log something that normally happens
    #. > log.info("listening on port", 8080)
    info = -> outputlog(6, "INFO", args)
    #. notice(*values): log something normal but important
    notice = -> outputlog(5, "NOTICE", args)
    #. warning(*values): log something that may be a problem
    warning = -> outputlog(4, "WARNING", args)
    #. error(*values): log something that went wrong
    error = -> outputlog(3, "ERROR", args)
    #. fatal(*values): log something the program cannot go on after; it does not stop it
    fatal = -> outputlog(2, "FATAL", args) # TODO actually kill the system here? or the task?
}

