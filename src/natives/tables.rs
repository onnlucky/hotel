// The method tables of the kinds: name and native. `todo` throws: that native is not there (yet).
// A None is a method modules/init.tl installs. An object's doc comment (`//. object ...`) is on its
// table, the doc of each method on the function that implements it.

use super::buffers;
use super::functions;
use super::maps;
use super::sets;
use super::iterate;
use super::kinds;
use super::lists;
use super::numbers;
use super::regex;
use super::frames;
use super::image;
use super::process;
use super::strings;
use super::todo;
use super::weakmap;
use crate::vm::NativeFn;

//. Int: the class of whole numbers, see `Number`
//
//. Num: the class of whole numbers too big for 64 bits, see `Number`
//
//. Env: the global names that code runs with, for `eval`
//
//. IdentitySet: a set where two lists or objects are only the same if they are one and the same, not when they are equal
//
//. MsgQueue: receives method calls as messages, to handle them one by one; hotel uses it for input and output

//. object Args: the arguments of a function; inside it `args` has them, also those it does not name
//. > f = (-> args.size); f(1, 2, 3) == 3
//. Args(*values): `Args(1, 2)` makes them, to call a function with later, see `invoke`
//. Args.has(key): true if there is an argument at this position (from 1) or with this name
//. Args.toList: a list of the arguments, without the named ones
//. Args.toObject: the same as `names`
pub const ARGS: &[(&str, Option<NativeFn>)] = &[
    ("this", Some(kinds::args_this)),
    ("msg", Some(kinds::args_msg)),
    ("block", Some(kinds::args_block)),
    ("lhs", Some(kinds::args_lhs)),
    ("rhs", Some(kinds::args_rhs)),
    ("names", Some(kinds::args_names)),
    ("toObject", Some(kinds::args_names)),
    ("toList", Some(kinds::args_slice)),
    ("namesmap", Some(kinds::args_namesmap)),
    ("size", Some(kinds::args_size)),
    ("has", Some(kinds::args_has)),
    ("get", Some(kinds::args_get)),
    ("first", Some(kinds::args_first)),
    ("last", Some(kinds::args_last)),
    ("slice", Some(kinds::args_slice)),
    ("each", Some(iterate::each)),
    ("map", Some(iterate::map)),
    ("find", Some(iterate::find)),
    ("reduce", Some(iterate::reduce)),
    ("filter", Some(iterate::filter)),
    ("flatten", None),
    ("join", Some(strings::join)),
    ("invoke", Some(kinds::args_invoke)),
];

pub const ARGS_STATICS: &[(&str, Option<NativeFn>)] = &[
    ("from", Some(kinds::args_from)),
];

//. object MutableList: a list that can change; made with `List.mutable(1, 2)` or `[1, 2].mutable`
//. methods it shares with `List`, like `filter` and `sort`, return a new list and do not change this one
//. to change the list itself use `add`, `insert`, `remove`, `list[index] = value`, or a method ending in `InPlace`
//. > xs = List.mutable(1, 2); xs.add(3); xs[1] = 9; xs.toList == [9, 2, 3]
pub const MUTABLELIST: &[(&str, Option<NativeFn>)] = &[
    ("toList", Some(kinds::mlist_to_list)),
    ("toBytes", Some(buffers::list_to_bytes)),
    ("toSet", Some(lists::to_set)),
    ("mutable", Some(lists::mutable)),
    ("has", Some(lists::has)),
    ("contains", Some(lists::has)),
    ("first", Some(lists::first)),
    ("last", Some(lists::last)),
    ("size", Some(kinds::mlist_size)),
    ("clear", Some(lists::clear)),
    ("get", Some(kinds::mlist_get)),
    ("call", Some(kinds::mlist_get)),
    ("set", Some(kinds::mlist_set)),
    ("add", Some(kinds::mlist_add)),
    ("cat", Some(lists::mlist_cat)),
    ("pop", Some(kinds::mlist_pop)),
    ("remove", Some(lists::mlist_remove)),
    ("insert", Some(lists::insert)),
    ("slice", Some(lists::mlist_slice)),
    ("splice", Some(lists::splice)),
    ("reverse", Some(lists::reverse)),
    ("reverseInPlace", Some(lists::reverse_in_place)),
    ("toChar", Some(lists::char_of)),
    ("addAll", None),
    ("prepend", Some(lists::mlist_prepend)),
    ("random", None),
    ("each", Some(iterate::each)),
    ("map", Some(iterate::map)),
    ("find", Some(iterate::find)),
    ("filter", Some(iterate::filter)),
    ("filterInPlace", None),
    ("reduce", Some(iterate::reduce)),
    ("min", Some(iterate::min)),
    ("max", Some(iterate::max)),
    ("sum", None),
    ("mean", None),
    ("median", None),
    ("sort", Some(iterate::sort)),
    ("sortInPlace", Some(iterate::sort_in_place)),
    ("randomize", None),
    ("randomizeInPlace", None),
    ("flatten", None),
    ("join", Some(strings::join)),
    ("any", Some(iterate::any)),
    ("all", Some(iterate::all)),
    ("count", Some(iterate::count)),
    ("isEmpty", Some(iterate::is_empty)),
    ("toString", None),
    ("indexOf", Some(iterate::index_of)),
];

pub const MUTABLELIST_STATICS: &[(&str, Option<NativeFn>)] = &[
];

// BLazy
pub const K_BLAZY: &[(&str, Option<NativeFn>)] = &[
    ("call", Some(functions::lazy_call)),
];

// BLazyData
pub const K_BLAZYDATA: &[(&str, Option<NativeFn>)] = &[
    ("call", Some(functions::lazy_call)),
];

//. Function.call(*args): call the function; `fn(1, 2)` does the same
//. Function.name: the name it was assigned to, or ""
//. Function.file: the file it was written in
//. Function.line: the line it starts on
//. Function.args: a list with a list for each parameter, starting with its name
// BClosure
pub const K_BCLOSURE: &[(&str, Option<NativeFn>)] = &[
    ("call", Some(functions::closure_call)),
    ("file", Some(functions::closure_file)),
    ("name", Some(functions::closure_name)),
    ("line", Some(functions::closure_line)),
    ("args", Some(functions::closure_args)),
    ("postable", Some(functions::closure_postable)),
    ("bytecode", Some(functions::closure_bytecode)),
];

//. object Frame: a piece of code with its variables, made by `eval(frame=true)`; run it with `run`
pub const K_FRAME: &[(&str, Option<NativeFn>)] = &[
    ("run", Some(frames::frame_run)),
    ("size", Some(frames::frame_size)),
    ("get", Some(frames::frame_get)),
    ("locals", Some(frames::frame_locals)),
    ("allStored", Some(frames::frame_all_stored)),
];

//. object Bytes: an immutable list of bytes: numbers from 0 to 255
//. Bytes(*values): `Bytes(...)` puts the bytes of the values one after the other
//. [values] numbers from 0 to 255, strings (as utf8), other bytes, buffers (which are read), or lists of those
//. `String(bytes)` reads them as text, and `bytes + value` adds the bytes of a value
//. > Bytes(104, "i") == "hi".toBytes
//. > Bytes("hi") + "!" + 10 == Bytes("hi!\n")
pub const BYTES: &[(&str, Option<NativeFn>)] = &[
    ("size", Some(buffers::bytes_size)),
    ("get", Some(buffers::bytes_get)),
    ("call", Some(buffers::bytes_get)),
    ("slice", Some(buffers::bytes_slice)),
    ("find", Some(buffers::bytes_find)),
    ("startsWith", Some(buffers::bytes_starts_with)),
    ("endsWith", Some(buffers::bytes_ends_with)),
    ("reverse", Some(buffers::bytes_reverse)),
    ("toList", Some(buffers::bytes_to_list)),
    ("toBytes", Some(buffers::bytes_to_bytes)),
    ("mutable", Some(buffers::bytes_mutable)),
    ("toHex", Some(buffers::bytes_to_hex)),
    ("toString", Some(buffers::bytes_to_string)),
    ("each", Some(iterate::each)),
    ("map", Some(iterate::map)),
    ("reduce", Some(iterate::reduce)),
    ("random", None),
    ("any", Some(iterate::any)),
    ("all", Some(iterate::all)),
    ("count", Some(iterate::count)),
    ("isEmpty", Some(iterate::is_empty)),
    ("indexOf", Some(iterate::index_of)),
];

pub const BYTES_STATICS: &[(&str, Option<NativeFn>)] = &[
    ("mutable", Some(buffers::bytes_mutable_new)),
];

//. object Buffer: a queue of bytes: `write` adds at the end, `read` takes from the front
//. > b = Buffer.new; b.write("hello"); b.readString(2) == "he" and b.size == 3
pub const K_BUFFER: &[(&str, Option<NativeFn>)] = &[
    ("size", Some(kinds::buffer_size)),
    ("compact", Some(buffers::compact)),
    ("clear", Some(buffers::clear)),
    ("rewind", Some(buffers::rewind)),
    ("read", Some(buffers::read)),
    ("readString", Some(buffers::read_string)),
    ("readByte", Some(buffers::read_byte)),
    ("_text", Some(buffers::buffer_text)),
    ("_line", Some(buffers::buffer_line)),
    ("_all", Some(buffers::buffer_all)),
    ("find", Some(buffers::find)),
    ("write", Some(buffers::write)),
    ("startsWith", Some(buffers::starts_with)),
    ("dump", Some(kinds::buffer_dump)),
    ("hexdump", Some(kinds::buffer_hexdump)),
];

// BufferStatic
pub const K_BUFFERSTATIC: &[(&str, Option<NativeFn>)] = &[
    ("new", Some(buffers::buffer_new)),
];

// Native
pub const K_NATIVE: &[(&str, Option<NativeFn>)] = &[
    ("call", Some(functions::native_call)),
];

// Debugger
pub const K_DEBUGGER: &[(&str, Option<NativeFn>)] = &[
    ("attach", Some(todo)), // _debugger_attach
    ("detach", Some(todo)), // _debugger_detach
    ("step", Some(todo)), // _debugger_step
    ("continue", Some(todo)), // _debugger_continue
    ("current", Some(todo)), // _debugger_current
    ("pos", Some(todo)), // _debugger_pos
    ("op", Some(todo)), // _debugger_op
    ("call", Some(todo)), // _debugger_call
    ("locals", Some(todo)), // _debugger_locals
];

//. object Object: functions for value objects, like `{x=1, y=2}`
pub const K_CONSTRUCTOR: &[(&str, Option<NativeFn>)] = &[
    ("call", Some(maps::object_from)),
    ("hash", Some(kinds::object_hash)),
    ("size", Some(kinds::object_size)),
    ("has", Some(kinds::object_has)),
    ("get", Some(kinds::object_get)),
    ("set", Some(kinds::object_set)),
    ("del", Some(kinds::object_del)),
    ("keys", Some(kinds::object_keys)),
    ("values", Some(kinds::object_values)),
    ("toMap", Some(maps::object_to_map)),
    ("merge", Some(kinds::object_merge)),
    ("inherit", Some(kinds::object_inherit)),
    ("each", Some(iterate::object_each)),
    ("map", Some(iterate::object_map)),
    ("filter", None),
];

// StackTrace
pub const K_STACKTRACE: &[(&str, Option<NativeFn>)] = &[
    ("size", Some(kinds::stacktrace_size)),
    ("get", Some(kinds::stacktrace_get)),
    ("frame", Some(kinds::stacktrace_frame)),
    ("task", Some(kinds::stacktrace_task)),
];

// Reader
pub const K_READER: &[(&str, Option<NativeFn>)] = &[
    ("read", Some(todo)), // _reader_read
    ("accept", Some(todo)), // _reader_accept
    ("isClosed", Some(todo)), // _reader_isClosed
    ("close", Some(todo)), // _reader_close
];

// Writer
pub const K_WRITER: &[(&str, Option<NativeFn>)] = &[
    ("write", Some(todo)), // _writer_write
    ("isClosed", Some(todo)), // _writer_isClosed
    ("close", Some(todo)), // _writer_close
];

// File
pub const K_FILE: &[(&str, Option<NativeFn>)] = &[
    ("port", Some(todo)), // _file_port
    ("ip", Some(todo)), // _file_ip
    ("peer_port", Some(todo)), // _file_peer_port
    ("peer_ip", Some(todo)), // _file_peer_ip
    ("isClosed", Some(todo)), // _file_isClosed
    ("close", Some(todo)), // _file_close
    ("reader", Some(todo)), // _file_reader
    ("writer", Some(todo)), // _file_writer
];

// Dir
pub const K_DIR: &[(&str, Option<NativeFn>)] = &[
    ("read", Some(todo)), // _dir_read
    ("each", Some(todo)), // _dir_each
    ("close", Some(todo)), // _dir_close
];

//. Child.isRunning: true if the program has not ended yet
//. Child.wait: wait for the program to end; returns its exit status
//. Child.in: the input of the program, to write to
//. Child.out: the output of the program, to read from
//. Child.err: the error output of the program, to read from
// Child
pub const K_CHILD: &[(&str, Option<NativeFn>)] = &[
    ("isRunning", Some(process::child_running)),
    ("wait", Some(process::child_wait)),
    ("in", Some(process::child_in)),
    ("out", Some(process::child_out)),
    ("err", Some(process::child_err)),
];

//. object Image: a grid of pixels, to draw on a `Canvas` or write to a PNG file; 0, 0 is the top left
//. > img = Image.new(3, 2); img.set(0, 0, "red"); img.writePNG("red.png")
pub const IMAGE: &[(&str, Option<NativeFn>)] = &[
    ("width", Some(image::image_width)),
    ("height", Some(image::image_height)),
    ("set", Some(image::image_set)),
    ("clear", Some(image::image_clear)),
    ("put", Some(image::image_put)),
    ("data", Some(image::image_data)),
    ("writePNG", Some(image::image_write_png)),
    ("toJSON", Some(image::image_to_json)),
];

pub const IMAGE_STATICS: &[(&str, Option<NativeFn>)] = &[
    ("new", Some(image::image_new)),
    ("fromData", Some(image::image_from_data)),
    ("fromGrid", Some(image::image_from_grid)),
];

//. object MutableMap: a map that can change; made with `Map.mutable` or `[a=1].mutable`; its keys are in no fixed order
//. methods it shares with `Map`, like `filter` and `sort`, return a new map and do not change this one
//. > m = Map.mutable(a=1); m["b"] = 2; m.toMap == [a=1, b=2]
pub const MUTABLEMAP: &[(&str, Option<NativeFn>)] = &[
    ("mutable", Some(maps::mmap_mutable)),
    ("size", Some(kinds::mmap_size)),
    ("clear", Some(maps::mmap_clear)),
    ("get", Some(maps::mmap_get)),
    ("call", Some(maps::mmap_get)),
    ("set", Some(kinds::mmap_set)),
    ("setAll", Some(maps::mmap_set_all)),
    ("has", Some(kinds::mmap_has)),
    ("del", Some(kinds::mmap_del)),
    ("keys", Some(maps::mmap_keys)),
    ("values", Some(maps::mmap_values)),
    //. MutableMap.toMap: an immutable copy of the map
    //. MutableMap.toObject: an object with the keys as fields; all keys must be strings
    ("toMap", Some(maps::mmap_to_map)),
    ("toObject", Some(maps::mmap_to_object)),
    ("each", Some(maps::mmap_each)),
    ("map", Some(iterate::map_map)),
    ("filter", Some(iterate::map_filter)),
    ("filterInPlace", None),
    ("any", Some(iterate::map_any)),
    ("all", Some(iterate::map_all)),
    ("count", Some(iterate::map_count)),
    ("isEmpty", Some(iterate::is_empty)),
    ("toString", None),
    ("find", Some(iterate::map_find)),
    ("reduce", Some(iterate::reduce)),
    ("min", Some(iterate::map_min)),
    ("max", Some(iterate::map_max)),
    ("sort", Some(iterate::map_sort)),
    ("toList", Some(iterate::map_to_list)),
];

pub const MUTABLEMAP_STATICS: &[(&str, Option<NativeFn>)] = &[
];

// IdentitySet
pub const IDENTITYSET: &[(&str, Option<NativeFn>)] = &[
    ("size", Some(sets::idset_size)),
    ("has", Some(sets::idset_has)),
    ("get", Some(sets::idset_get)),
    ("call", Some(sets::idset_get)),
    ("add", Some(sets::idset_add)),
    ("del", Some(sets::idset_del)),
    ("clear", Some(sets::idset_clear)),
    ("each", Some(iterate::each)),
    ("map", Some(iterate::map)),
    ("reduce", Some(iterate::reduce)),
];

pub const IDENTITYSET_STATICS: &[(&str, Option<NativeFn>)] = &[
    ("new", Some(sets::idset_new)),
];

//. object List: an immutable list of values: `[1, 2, 3]`, or `[]` without any
//. `list[1]` is the first element, `list[-1]` the last and `list[2:4]` a part; see `mutable` for a list that can change
//. List(*values): `List(...)` makes one of the values
//. > List(1, 2) == [1, 2]
pub const LIST: &[(&str, Option<NativeFn>)] = &[
    ("hash", Some(lists::hash)),
    ("toList", Some(lists::to_list)),
    ("toBytes", Some(buffers::list_to_bytes)),
    ("toSet", Some(lists::to_set)),
    ("mutable", Some(lists::mutable)),
    ("size", Some(kinds::list_size)),
    ("get", Some(kinds::list_get)),
    ("call", Some(kinds::list_get)),
    ("first", Some(kinds::list_first)),
    ("last", Some(kinds::list_last)),
    ("set", Some(lists::list_set)),
    ("add", Some(kinds::list_add)),
    ("prepend", Some(lists::prepend)),
    ("cat", Some(lists::list_cat)),
    ("slice", Some(kinds::list_slice)),
    ("remove", Some(lists::list_remove)),
    ("toChar", Some(lists::char_of)),
    ("reverse", Some(lists::reverse)),
    ("contains", Some(lists::has)),
    ("has", Some(lists::has)),
    ("addAll", None),
    ("flatten", None),
    ("join", Some(strings::join)),
    ("random", None),
    ("each", Some(iterate::each)),
    ("find", Some(iterate::find)),
    ("filter", Some(iterate::filter)),
    ("map", Some(iterate::map)),
    ("reduce", Some(iterate::reduce)),
    ("min", Some(iterate::min)),
    ("max", Some(iterate::max)),
    ("sum", None),
    ("mean", None),
    ("median", None),
    ("sort", Some(iterate::sort)),
    ("randomize", None),
    ("any", Some(iterate::any)),
    ("all", Some(iterate::all)),
    ("count", Some(iterate::count)),
    ("isEmpty", Some(iterate::is_empty)),
    ("toString", None),
    ("indexOf", Some(iterate::index_of)),
];

pub const LIST_STATICS: &[(&str, Option<NativeFn>)] = &[
    ("mutable", Some(lists::list_mutable_new)),
];

//. object Map: an immutable map from keys to values, in the order they were added: `[a=1, "x y"=2]`, or `[=]` without any
//. `map[key]` is the value of a key; keys are compared by value, so `1` and `1.0` are the same key
//. Map(*maps, **entries): `Map(...)` makes one of named arguments, and of maps, objects or [key, value] lists
//. > Map(a=1, b=2) == [a=1, b=2]
//. > Map([1, "one"], [a=1]) == [1="one", a=1]
pub const MAP: &[(&str, Option<NativeFn>)] = &[
    ("hash", Some(maps::map_hash)),
    ("size", Some(kinds::map_size)),
    ("get", Some(kinds::map_get)),
    ("call", Some(kinds::map_get)),
    ("has", Some(kinds::map_has)),
    ("set", Some(maps::map_set)),
    ("del", Some(maps::map_del)),
    ("keys", Some(maps::map_keys)),
    ("values", Some(maps::map_values)),
    ("toObject", Some(maps::map_to_object)),
    ("toMap", Some(maps::map_to_map)),
    ("mutable", Some(maps::map_mutable)),
    ("each", Some(iterate::map_each)),
    ("map", Some(iterate::map_map)),
    ("filter", Some(iterate::map_filter)),
    ("setAll", None),
    ("any", Some(iterate::map_any)),
    ("all", Some(iterate::map_all)),
    ("count", Some(iterate::map_count)),
    ("isEmpty", Some(iterate::is_empty)),
    ("toString", None),
    ("find", Some(iterate::map_find)),
    ("reduce", Some(iterate::reduce)),
    ("min", Some(iterate::map_min)),
    ("max", Some(iterate::map_max)),
    ("sort", Some(iterate::map_sort)),
    ("toList", Some(iterate::map_to_list)),
    ("first", Some(iterate::map_first)),
    ("last", Some(iterate::map_last)),
];

pub const MAP_STATICS: &[(&str, Option<NativeFn>)] = &[
    ("mutable", Some(maps::map_mutable_new)),
];

//. object MutableBytes: bytes that can change; made with `Bytes.mutable(1, 2)` or `bytes.mutable`
//. methods it shares with `Bytes`, like `reverse`, return new `Bytes` and do not change this one
//. > b = Bytes.mutable(1, 2); b[1] = 0xFF; b.toBytes == Bytes(255, 2)
pub const MUTABLEBYTES: &[(&str, Option<NativeFn>)] = &[
    ("size", Some(buffers::bytes_size)),
    ("get", Some(buffers::bytes_get)),
    ("call", Some(buffers::bytes_get)),
    ("slice", Some(buffers::bytes_slice)),
    ("find", Some(buffers::bytes_find)),
    ("startsWith", Some(buffers::bytes_starts_with)),
    ("endsWith", Some(buffers::bytes_ends_with)),
    ("reverse", Some(buffers::bytes_reverse)),
    ("toList", Some(buffers::bytes_to_list)),
    ("toBytes", Some(buffers::bytes_to_bytes)),
    ("mutable", Some(buffers::bytes_mutable)),
    ("toHex", Some(buffers::bytes_to_hex)),
    ("toString", Some(buffers::bytes_to_string)),
    ("each", Some(iterate::each)),
    ("map", Some(iterate::map)),
    ("reduce", Some(iterate::reduce)),
    ("random", None),
    ("any", Some(iterate::any)),
    ("all", Some(iterate::all)),
    ("count", Some(iterate::count)),
    ("isEmpty", Some(iterate::is_empty)),
    ("indexOf", Some(iterate::index_of)),
    ("set", Some(buffers::mb_set)),
    ("add", Some(buffers::mb_add)),
    ("insert", Some(buffers::mb_insert)),
    ("remove", Some(buffers::mb_remove)),
    ("splice", Some(buffers::mb_splice)),
    ("pop", Some(buffers::mb_pop)),
    ("clear", Some(buffers::mb_clear)),
    ("reverseInPlace", Some(buffers::mb_reverse_in_place)),
];

//. object MutableSet: a set that can change; made with `Set.mutable(1, 2)` or `[|1, 2|].mutable`
//. methods it shares with `Set`, like `filter` and `union`, return a new set and do not change this one
//. > s = Set.mutable(1, 2); s.add(3).del(1); s.toSet == [|2, 3|]
pub const MUTABLESET: &[(&str, Option<NativeFn>)] = &[
    ("size", Some(sets::mset_size)),
    ("has", Some(sets::mset_has)),
    ("find", Some(iterate::set_find)),
    ("indexOf", Some(sets::mset_index_of)),
    ("slice", Some(sets::mset_slice)),
    ("get", Some(sets::mset_get)),
    ("add", Some(sets::mset_add)),
    ("addAll", Some(sets::mset_add_all)),
    ("del", Some(sets::mset_del)),
    ("clear", Some(sets::mset_clear)),
    ("union", Some(sets::mset_union)),
    ("intersect", Some(sets::mset_intersect)),
    ("difference", Some(sets::mset_difference)),
    ("unionInPlace", Some(sets::mset_union_in_place)),
    ("intersectInPlace", Some(sets::mset_intersect_in_place)),
    ("differenceInPlace", Some(sets::mset_difference_in_place)),
    ("toSet", Some(sets::mset_to_set)),
    ("toList", Some(sets::mset_to_list)),
    ("mutable", Some(sets::mset_mutable)),
    ("random", None),
    ("each", Some(iterate::each)),
    ("map", Some(iterate::map)),
    ("reduce", Some(iterate::reduce)),
    ("filter", Some(iterate::filter)),
    ("filterInPlace", None),
    ("sort", Some(iterate::sort)),
    ("sortInPlace", None),
    ("min", Some(iterate::min)),
    ("max", Some(iterate::max)),
    ("sum", None),
    ("mean", None),
    ("median", None),
    ("join", Some(strings::join)),
    ("first", None),
    ("last", None),
    ("any", Some(iterate::any)),
    ("all", Some(iterate::all)),
    ("count", Some(iterate::count)),
    ("isEmpty", Some(iterate::is_empty)),
    ("toString", None),
    ("subsetOf", None),
    ("disjoint", None),
];

// Int
pub const K_INT: &[(&str, Option<NativeFn>)] = &[
    ("hash", Some(numbers::hash)),
    ("bytes", Some(numbers::int_bytes)),
    ("abs", Some(kinds::number_abs)),
    ("toChar", Some(kinds::number_to_char)),
    ("toString", Some(numbers::int_to_string)),
    ("floor", Some(kinds::self_)),
    ("round", Some(kinds::number_round)),
    ("ceil", Some(kinds::self_)),
    ("trunc", Some(kinds::self_)),
    ("precision", Some(numbers::number_precision)),
    ("times", Some(iterate::times)),
    ("to", Some(iterate::to)),
    ("+", Some(kinds::number_op_add)),
    ("-", Some(kinds::number_op_sub)),
    ("*", Some(kinds::number_op_mul)),
    ("/", Some(kinds::number_op_div)),
    ("/.", Some(numbers::op_fdiv)),
    ("%", Some(numbers::op_mod)),
    ("**", Some(numbers::op_pow)),
    ("<<", Some(numbers::op_lsh)),
    (">>", Some(numbers::op_rsh)),
    (">>>", Some(numbers::op_rrsh)),
    ("<", Some(kinds::number_lt)),
    ("<=", Some(kinds::number_lte)),
    (">", Some(kinds::number_gt)),
    (">=", Some(kinds::number_gte)),
];

// intStatic
pub const K_INTSTATIC: &[(&str, Option<NativeFn>)] = &[
    ("_methods", None),
];

//. object Float: a binary floating point number: fast to calculate with, but rounded; `0.1 + 0.2` is not quite 0.3
//. Float(value): write `1.5f` for a float in code; numbers without the `f` are exact
//. `Float(value)` converts a number or a string to one, or gives null if the string holds no number
//. > Float(0.1) + Float(0.2) != 0.3
pub const K_FLOAT: &[(&str, Option<NativeFn>)] = &[
    ("hash", Some(numbers::hash)),
    ("bytes", Some(numbers::float_bytes)),
    ("abs", Some(kinds::number_abs)),
    ("floor", Some(kinds::number_floor)),
    ("round", Some(kinds::number_round)),
    ("ceil", Some(kinds::number_ceil)),
    ("trunc", Some(kinds::number_trunc)),
    ("precision", Some(numbers::number_precision)),
    ("toString", Some(numbers::float_to_string)),
    ("+", Some(kinds::number_op_add)),
    ("-", Some(kinds::number_op_sub)),
    ("*", Some(kinds::number_op_mul)),
    ("/", Some(kinds::number_op_div)),
    ("/.", Some(numbers::op_fdiv)),
    ("%", Some(numbers::op_mod)),
    ("**", Some(numbers::op_pow)),
    ("<<", Some(numbers::op_lsh)),
    (">>", Some(numbers::op_rsh)),
    (">>>", Some(numbers::op_rrsh)),
    ("<", Some(kinds::number_lt)),
    ("<=", Some(kinds::number_lte)),
    (">", Some(kinds::number_gt)),
    (">=", Some(kinds::number_gte)),
];

//. object Number: a whole number like `42` of any size, a `Decimal` like `1.50`, or a `Float` like `1.5f`
//. Number.hash: a number made from this one, the same for equal numbers
//. Number.bytes: the lowest 32 bits as 4 `Bytes`, highest first
//. Number.toString: the number as text
// Num
pub const K_NUM: &[(&str, Option<NativeFn>)] = &[
    ("toString", Some(numbers::int_to_string)),
    ("abs", Some(kinds::number_abs)),
    ("bytes", Some(numbers::num_bytes)),
    ("floor", Some(kinds::self_)),
    ("round", Some(kinds::number_round)),
    ("ceil", Some(kinds::self_)),
    ("trunc", Some(kinds::self_)),
    ("precision", Some(numbers::number_precision)),
    ("+", Some(kinds::number_op_add)),
    ("-", Some(kinds::number_op_sub)),
    ("*", Some(kinds::number_op_mul)),
    ("/", Some(kinds::number_op_div)),
    ("/.", Some(numbers::op_fdiv)),
    ("%", Some(numbers::op_mod)),
    ("**", Some(numbers::op_pow)),
    ("<<", Some(numbers::op_lsh)),
    (">>", Some(numbers::op_rsh)),
    (">>>", Some(numbers::op_rrsh)),
    ("<", Some(kinds::number_lt)),
    ("<=", Some(kinds::number_lte)),
    (">", Some(kinds::number_gt)),
    (">=", Some(kinds::number_gte)),
];

// nconstructor
pub const K_NCONSTRUCTOR: &[(&str, Option<NativeFn>)] = &[
    ("fromBytes", Some(todo)), // _Num_fromBytes
    ("_methods", None),
];

// fconstructor
pub const K_FCONSTRUCTOR: &[(&str, Option<NativeFn>)] = &[
    ("call", Some(numbers::float_new)),
    ("_methods", None),
];

//. object Decimal: an exact number with digits after the point, like `0.1` or `2.50`
//. adding and multiplying is exact up to 6 digits after the point, longer results are rounded; see `Decimal.precision`
//. Decimal(value, digits, rounding): `Decimal(...)` converts a number or a string to one, or gives null if the string holds no number
//. [digits] round it to this many digits after the point
//. [rounding] how to round, see `Number.round`
//. > 0.1 + 0.2 == 0.3
//. > Decimal(1, 2).toString == "1.00"
pub const K_DECIMAL: &[(&str, Option<NativeFn>)] = &[
    ("hash", Some(numbers::hash)),
    ("toString", Some(numbers::decimal_to_string)),
    ("abs", Some(kinds::number_abs)),
    ("floor", Some(kinds::number_floor)),
    ("round", Some(kinds::number_round)),
    ("ceil", Some(kinds::number_ceil)),
    ("trunc", Some(kinds::number_trunc)),
    ("precision", Some(numbers::number_precision)),
    ("+", Some(kinds::number_op_add)),
    ("-", Some(kinds::number_op_sub)),
    ("*", Some(kinds::number_op_mul)),
    ("/", Some(kinds::number_op_div)),
    ("/.", Some(numbers::op_fdiv)),
    ("%", Some(numbers::op_mod)),
    ("**", Some(numbers::op_pow)),
    ("<<", Some(numbers::op_lsh)),
    (">>", Some(numbers::op_rsh)),
    (">>>", Some(numbers::op_rrsh)),
    ("<", Some(kinds::number_lt)),
    ("<=", Some(kinds::number_lte)),
    (">", Some(kinds::number_gt)),
    (">=", Some(kinds::number_gte)),
];

// dconstructor
pub const K_DCONSTRUCTOR: &[(&str, Option<NativeFn>)] = &[
    ("call", Some(numbers::decimal_new)),
    ("precision", Some(numbers::decimal_precision)),
    ("rounding", Some(numbers::decimal_rounding)),
    ("_methods", None),
];

// Class
pub const CLASS: &[(&str, Option<NativeFn>)] = &[
    ("name", Some(todo)), // _Class_name
    ("class", Some(todo)), // _Class_class
];

// UserClass
pub const USERCLASS: &[(&str, Option<NativeFn>)] = &[
    ("name", Some(todo)), // _userclass_name
    ("call", Some(todo)), // _userclass_call
];

// Queue
pub const K_QUEUE: &[(&str, Option<NativeFn>)] = &[
    ("add", Some(todo)), // _queue_add
    ("get", Some(todo)), // _queue_get
    ("poll", Some(todo)), // _queue_poll
];

// MsgQueue
pub const K_MSGQUEUE: &[(&str, Option<NativeFn>)] = &[
    ("input", Some(todo)), // _msg_queue_input
    ("get", Some(todo)), // _msg_queue_get
    ("poll", Some(todo)), // _msg_queue_poll
];

// Message
pub const K_MESSAGE: &[(&str, Option<NativeFn>)] = &[
    ("reply", Some(todo)), // _message_reply
    ("throw", Some(todo)), // _message_throw
    ("name", Some(todo)), // _message_name
    ("get", Some(todo)), // _message_get
];

pub const K_REGEX: &[(&str, Option<NativeFn>)] = &[
    ("find", Some(regex::regex_find)),
    ("match", Some(regex::regex_match)),
    ("pattern", Some(regex::regex_pattern)),
    ("size", Some(regex::regex_size)),
    ("toString", Some(regex::regex_to_string)),
];

// RegexStatic
pub const K_REGEXSTATIC: &[(&str, Option<NativeFn>)] = &[
    ("call", Some(regex::regex_new)),
];

//. object Match: what a regular expression matched: `match[1]` is its first group, the first part in `( )`
pub const K_MATCH: &[(&str, Option<NativeFn>)] = &[
    ("main", Some(regex::match_main)),
    ("size", Some(regex::match_size)),
    ("get", Some(regex::match_get)),
    ("group", Some(regex::match_group)),
    ("toString", Some(regex::match_to_string)),
];

//. object Set: an immutable set: each value is in it once, in the order they were added: `[|1, 2|]`, or `[||]` without any
//. values are the same if they are `==`, so `1` and `1.0` are; for two sets `a | b`, `a & b` and `a - b` give
//. all elements, those in both, and those only in the first
//. Set(*values): `Set(...)` makes one of the values
//. > Set(1, 2, 1) == [|1, 2|]
pub const SET: &[(&str, Option<NativeFn>)] = &[
    ("hash", Some(sets::hash)),
    ("size", Some(sets::set_size)),
    ("has", Some(sets::set_has)),
    ("find", Some(iterate::set_find)),
    ("indexOf", Some(sets::set_index_of)),
    ("call", Some(sets::set_index_of)),
    ("get", Some(sets::set_get)),
    ("slice", Some(sets::set_slice)),
    ("add", Some(sets::set_add)),
    ("del", Some(sets::set_del)),
    ("union", Some(sets::set_union)),
    ("intersect", Some(sets::set_intersect)),
    ("difference", Some(sets::set_difference)),
    ("toList", Some(sets::set_to_list)),
    ("toSet", Some(sets::set_to_set)),
    ("mutable", Some(sets::set_mutable)),
    ("random", None),
    ("each", Some(iterate::each)),
    ("map", Some(iterate::map)),
    ("reduce", Some(iterate::reduce)),
    ("filter", Some(iterate::filter)),
    ("sort", Some(iterate::sort)),
    ("min", Some(iterate::min)),
    ("max", Some(iterate::max)),
    ("sum", None),
    ("mean", None),
    ("median", None),
    ("join", Some(strings::join)),
    ("first", None),
    ("last", None),
    ("addAll", None),
    ("any", Some(iterate::any)),
    ("all", Some(iterate::all)),
    ("count", Some(iterate::count)),
    ("isEmpty", Some(iterate::is_empty)),
    ("toString", None),
    ("subsetOf", None),
    ("disjoint", None),
];

pub const SET_STATICS: &[(&str, Option<NativeFn>)] = &[
    ("mutable", Some(sets::set_mutable_new)),
];

//. object String: immutable text, a row of unicode characters; `s[1]` is the first, itself a string
//. `"$name"` or `"$(expression)"` in a string puts in a value; in single quotes, `'$name'`, it does not
//. > "a" + 1 == "a1" and "hello"[2:4] == "ell"
pub const STRING: &[(&str, Option<NativeFn>)] = &[
    ("toString", Some(kinds::self_)),
    ("toSym", Some(strings::to_sym)),
    ("intern", Some(strings::intern)),
    ("isInterned", Some(strings::is_interned)),
    ("size", Some(kinds::string_size)),
    ("byteSize", Some(strings::byte_size)),
    ("bytes", Some(strings::to_bytes)),
    ("toBytes", Some(strings::to_bytes)),
    ("hash", Some(strings::hash)),
    ("startsWith", Some(kinds::string_starts_with)),
    ("endsWith", Some(kinds::string_ends_with)),
    ("find", Some(strings::find)),
    ("get", Some(kinds::string_get)),
    ("call", Some(kinds::string_get)),
    ("code", Some(kinds::string_code)),
    ("lower", Some(strings::lower)),
    ("upper", Some(strings::upper)),
    ("slice", Some(kinds::string_slice)),
    ("cat", Some(kinds::string_cat)),
    ("escape", Some(strings::escape)),
    ("trim", Some(kinds::string_trim)),
    ("reverse", Some(strings::reverse)),
    ("times", Some(strings::times)),
    ("each", Some(iterate::each)),
    ("map", Some(iterate::map)),
    ("random", None),
    ("isEmpty", Some(iterate::is_empty)),
    ("split", Some(strings::split)),
    ("replace", Some(strings::replace)),
    ("eval", None),
    ("+", Some(strings::add)),
    ("*", Some(strings::mul)),
];

pub const STRING_STATICS: &[(&str, Option<NativeFn>)] = &[
    ("cat", Some(strings::cat)),
];

// Task
pub const K_TASK: &[(&str, Option<NativeFn>)] = &[
    ("id", Some(todo)), // _task_id
    ("run", Some(todo)), // _task_run
    ("isDone", Some(todo)), // _task_isDone
    ("abort", Some(todo)), // _task_abort
    ("wait", Some(todo)), // _task_wait
    ("value", Some(todo)), // _task_wait
    ("errorStack", Some(todo)), // _task_errorStack
    ("toString", Some(todo)), // _task_toString
    ("add", Some(todo)), // _task_add
    ("get", Some(todo)), // _task_get
    ("poll", Some(todo)), // _task_poll
    ("background", Some(todo)), // _task_background
];

//. Bool.toString: "true" or "false"
//. Bool.hash: a number, one for true and another for false
// Bool
pub const K_BOOL: &[(&str, Option<NativeFn>)] = &[
    ("hash", Some(numbers::hash)),
    ("toString", Some(numbers::bool_to_string)),
];

// Var
pub const K_VAR: &[(&str, Option<NativeFn>)] = &[
    ("get", Some(todo)), // _var_get
    ("set", Some(todo)), // _var_set
];

//. object WeakMap: a map for extra data about objects: it does not keep its keys, and an entry goes when its key does
//. keys are compared by identity, so they are what can change (mutable objects and collections), functions and tasks
//. data that holds its own key can stay a while longer; see `WeakValueMap` for a map that does not keep its values
//. > extra = WeakMap.new; xs = [1].mutable; extra[xs] = "my list"; extra[xs] == "my list"
//
//. object WeakValueMap: a map that does not keep its values: an entry goes when nothing else holds its value
//. for a cache that gives everyone the same object for a key, for as long as someone uses it; keys are
//. compared by value and are kept; values that hold each other in a circle can stay a while longer
//. > docs = WeakValueMap.new; doc = [1].mutable; docs["a"] = doc; docs["a"] == doc
pub const WEAKMAP: &[(&str, Option<NativeFn>)] = &[
    ("size", Some(weakmap::size)),
    ("get", Some(weakmap::get)),
    ("call", Some(weakmap::get)),
    ("has", Some(weakmap::has)),
    ("set", Some(weakmap::set)),
    ("del", Some(weakmap::del)),
    ("clear", Some(weakmap::clear)),
    ("toMap", Some(weakmap::to_map)),
];

pub const WEAKMAP_STATICS: &[(&str, Option<NativeFn>)] = &[
    ("new", Some(weakmap::new)),
];

pub const WEAKVALUEMAP_STATICS: &[(&str, Option<NativeFn>)] = &[
    ("new", Some(weakmap::new_values)),
];
