# A module (or a script) that uses a name that is not known and is its own file name loads itself, again
# and again: `tl module-loads-itself.tl` is fine, but save this as loop.tl and run it: it never ends and
# the memory grows. The same for two modules that use each other.
# Seems wrong: `resolve2` in modules/init.tl only knows a module once it has run (`_modules.set`), not
# that it is being loaded; a mark for "loading" has to know the task, as two tasks may load one at once.
print loop.something
