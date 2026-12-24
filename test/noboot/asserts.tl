out("step 1\n")
(
    catch: out("ok\n")
    assert("oeps" == "no way")
    out("fail\n")
)
out("step 2\n")
(
    assert(not "oeps" == "no way")
)
out("step 3\n")
(
    assert("oeps" != "no way", "must be unequal")
)
out("step 4\n")
(
    catch: out("ok\n")
    assert(false, "last", "is", "false", "so", "fail")
)
out("done\n")
