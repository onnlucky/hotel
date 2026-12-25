s = "the quick brown fox jumps over the lazy dog"
ws = s.split(" ")
print ws.size, ws[1], ws[-1], ws[2:4]
print s[1:3], s[-3:], s[:-5].size, s[5:4] == "", s[40:100]
print s.upper, s.reverse
print s.find("quick"), s.find("the", 5), s.find("zzz")
print s.replace("the", "a")
print ws.map(w -> w[1].upper + w[2:]).join(" ")
counts = Map.mutable(default=0)
s.each: c -> counts[c] += 1 if c != " "
print counts.toList.filter(e -> e[2] > 2).sort
print ws.sort, ws.map(w -> w.size)
caesar = t, k -> t.map(c -> { c >= "a" and c <= "z" }: ((c.code - 97 + k) % 26 + 97).toChar
                            { }: c).join
e = caesar(s, 13)
print e
print caesar(e, 13) == s
pal = x -> x == x.reverse
print ["racecar", "abc", "", "a", "abba"].map(x -> pal(x))
print "ab".times(3), "a,b,,c".split(",", keepempty=false), "a,b,,c".split(",", keepempty=true)
print " pad ".trim + "|", "abc".startsWith("ab"), "abc".endsWith("bc"), "abc".startsWith("bc")
print "héllo €"[2], "héllo €".size, "héllo €".byteSize, "héllo €".reverse, "héllo".upper
print "a" < "b", "abc" < "abd", "B" < "a", "" < "a"
rle = t ->
    var out = ""
    var i = 1
    while i <= t.size:
        var j = i
        while j < t.size and t[j + 1] == t[i]: j += 1
        out += "$(j - i + 1)$(t[i])"
        i = j + 1
    out
print rle("aaabbbccd"), rle(""), rle("x")
