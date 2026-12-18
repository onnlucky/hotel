---
title: hotel — embeddable editor
heading: Embeddable editor
footer: Examples: [Fibonacci](example-fibonacci.html) · [Dining philosophers](example-philosophers.html) · [Game of Life](example-life.html)
---

Three files — `hotel.css`, `hotel.js`, and `hotel.wasm` (with all modules embedded) — turn ordinary `<pre><code>` blocks on any web page into live Hotel editors. The wasm binary is fetched and compiled once and shared across all editors on the page.

```html
<link rel="stylesheet" href="hotel.css">
<script src="hotel.js"></script>

<pre class="hotel"><code>x = 10</code></pre>
<pre class="hotel"><code>x * 2</code></pre>

<script>
  Hotel.upgrade("pre.hotel", { shared: true })
</script>
```

## Shared scope across blocks

With `{ shared: true }` (or `Hotel.notebook("pre.hotel")`), multiple code blocks share one VM and one scope. Edit `x` in the first block — the second and third blocks update live and autocomplete names from earlier blocks.

```hotel title="block 1"
x = 10
scale = n -> n * x
```

```hotel title="block 2"
ys = 1.to(5).map: n -> scale(n)
ys.sum
```

```hotel title="block 3" toolbar=false
# toolbar=false for minimal inline blocks
assert ys == [10, 20, 30, 40, 50]
"sum is $(ys.sum)"
```
