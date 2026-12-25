test "basic strftime example":
    assert strftime("%c", gmtime(1406703361)) == "Wed Jul 30 06:56:01 2014"
    # a number is shown in the timezone of the computer
    assert strftime("%c", 1406703361) == strftime("%c", localtime(1406703361))

test "strptime":
    test = "23:55:03.684"
    tm, chars = strptime("%H:%M:%S.", test)
    assert tm.hour == 23
    assert tm.min == 55
    assert tm.sec == 03
    assert tm.isdst == 0
    assert test[:chars] == strftime("%H:%M:%S.", tm)
    assert test[chars + 1:] == "684"

test "time of a time object is in its own timezone":
    assert time(gmtime(1700000000)) == 1700000000
    assert time(localtime(1700000000)) == 1700000000
    assert time(strptime("%Y-%m-%d %z", "1970-01-02 +0100")) == 82800
    assert time(strptime("%Y-%m-%d %z", "1970-01-02 +0000")) == 86400
    # without one it is local
    assert localtime(time(strptime("%Y-%m-%d", "1970-01-02"))).mday == 2
