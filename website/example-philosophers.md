---
title: Hotel — Dining Philosophers
heading: Dining Philosophers
footer: More examples: [Fibonacci Spiral](example-fibonacci.html)
---

![Artistic impression of the dining philosopher problem.](dining-philosophers.jpg)

Five philosophers are sitting around a table. Each with a plate in front of them and one fork between two plates. Five forks between five philosophers. Yet to eat, a philosopher uses two forks, luckily they don't mind sharing. But because these philosphers think so hard about the nature of things, their behavior in the real world is without any thought. This might go wrong.

Let's model this in Hotel. Starting with a `Fork` class. It has a mutable field, making it a mutable object. This is important, because all code in hotel runs in a `Task`. And many tasks can be running all at once. Mutable objects can only be accessed by one task at a time. For our philosphers this means that only one can be holding a particular fork, another philosopher trying to pick up the same fork will have to wait in line.
```hotel title="1. Fork"
class Fork(id):
    var holder = null
    pickUp = who ->
        holder = who
        args.block.call
        holder = null
```

Then a `Philosopher` class. When they are going to dine, they start out thinking, then they will pick up one of the two forks beside their plate, then think a bit more, pick up the last fork, think, eat, and finally put down their forks. Thinking is simulated with `Task.yield`.
```hotel title="2. Philosopher"
class Philosopher(id, leftFork, rightFork):
    think = -> Task.yield
    dine = decideOrder ->
        first, second = decideOrder(leftFork, rightFork)
        think()
        first.pickUp id:
            think()
            second.pickUp id:
                think()
        "ate"
```

Let's make a list of forks and a list of philosphers, each with their left and right fork.
```hotel title="3. Setting the table"
forks = List.fill(5): i -> Fork(i)
philosophers = List.fill(forks.size): i -> Philosopher(i, forks[i], forks.get(i + 1, wrap=true))
```

Since these philosophers don't want to think about eating, we decide for them, then we let them dine.
```hotel title="4. As one task"
leftThenRight = a, b -> return a, b
show philosophers.map(p -> p.dine(leftThenRight))
```

They all eat, no problem at all. But that is because this is all running in one task. So one philosopher finishes eating before the next starts to dine.

If we use the `!` syntax, they all dine inside their own task. Now the first `.map` function is done before the philosophers have even started eating! This results in a list of `Task`s, hence the second `.map` function that waits on the results of those tasks.
```hotel title="5. Each their own task"
show philosophers.map(p -> !p.dine(leftThenRight)).map(p -> p.result)
```

That does not work! One philosopher didn't eat. His task ended with a deadlock error instead. Because the first philosopher, when trying to pick up its second fork, finds all of them already taken. How long can he wait? So smart in their thinking, yet so simpleton in their manners, if Hotel didn't discover this situation, they would starve.

You can explore the error more, by expanding the result, and clicking the red "stack" button. This will focus the editor on the error.

One solution is to give them more forks, but that is cheating. We can also give them a different order to pick up the forks.
```hotel title="6. A better decision"
lowerFirst = a, b ->
    { a.id < b.id }: return a, b
    {             }: return b, a
show philosophers.map(p -> !p.dine(lowerFirst)).map(t -> t.result)
```

Why did that work? Because one philosopher sits next to a right fork, that is lower in number than his left fork. He has to wait to pick up his first fork. Leaving one fork extra for the other 4, at least one can eat.

Here ends this example. But there is more to explore!

If we use a different decision model:
```hotel title="7. A random decision"
randomFirst = a, b ->
    { [false, true].random() }: return a, b
    {                        }: return b, a
100.times:
    philosophers.map(p -> !p.dine(randomFirst)).map(t -> t.value)
```

It sometimes works. Sometimes does not. (Notice we are now using `t.value`, which works like `t.result` but throws if the result was an error.)

And actually, because we use `Task.yield` in `Philosopher.think`, the full program always runs in exactly the same order. Try replacing that with `wait(random(100)/1000)`, so that the timing changes with every run.

```hotel title="8. It works all the time"
100.times:
    philosophers.map(p -> !p.dine(lowerFirst)).map(t -> t.value)
```

Apparently we can have a decision strategy that works some of the time, and a decision strategy that always works. Or does it still fail if we just run it often enough?

Running 100 times with random delays can catch bugs, but it can never prove there isn't a rare timing that still deadlocks. Hotel can prove this directly using `explore.check`: it runs code inside a controlled task, and any further tasks that start from the first. It will then systemantically explore all possible interleavings where tasks interact. (Somewhat optimized using a technique called [dynamic partial order reduction](https://en.wikipedia.org/wiki/Partial_order_reduction)).

```hotel title="9. Proving it in Hotel"
show(explore.check: philosophers.map(p -> !p.dine(leftThenRight)).map(t -> t.result))
show(explore.check: philosophers.map(p -> !p.dine(randomFirst)).map(t -> t.value))
```

```hotel title="10. Checking all interleavings might take some time."
show(explore.check: philosophers.map(p -> !p.dine(lowerFirst)).map(t -> t.value))
```

- TODO: a shortcoming of the live editor, Tasks aren't tracked and stopped, so `wait(minutes)` will behave strangely while editing.
- TODO: debugging multiple tasks is not the best experience yet.
