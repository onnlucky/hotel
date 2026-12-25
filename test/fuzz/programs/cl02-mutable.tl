mutable class Acc(var bal(=0), name):
    var log = List.mutable
    dep = n -> log.add(n); bal += n; this
    wd = n ->
        throw "poor $name" if n > bal
        bal -= n
        log.add(-n)
        this
    hist = -> log.toList
a = Acc(name="ann")
b = Acc(10, "bob")
a.dep(5).dep(7).wd(3)
print a.bal, a.hist, b.bal
e = (catch: e -> return e
     b.wd(11))
print e
print b.bal, a == a, a == b, a == Acc(9, "ann")
b.bal = 99
b.bal += 1
b.bal *= 2
print b.bal
mutable class Node(val):
    var next = null
    link = n -> next = n; n
n1 = Node(1); n2 = Node(2)
n1.link(n2).link(n1)
print n1.next.next.next.val, n1.next.next == n1
s = [|n1, n2, n1|]
print s.size
mutable class Stack:
    var items = []
    push = x -> items = items.add(x); this
    pop = ->
        x = items[-1]
        items = items[:-2]
        x
    size = -> items.size
st = Stack()
st.push(1).push(2).push(3)
print st.pop, st.pop, st.size, st.pop, st.pop == undefined, st.size
