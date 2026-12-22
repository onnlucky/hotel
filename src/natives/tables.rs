// The method tables of the kinds: name and native. `todo` throws: that native is not there (yet).
// A None is a method modules/init.tl installs. An object's doc comment (`//. object ...`) is on its
// table, the doc of each method on the function that implements it.

use super::buffers;
use super::functions;
use super::maps;
use super::sets;
use super::kinds;
use super::lists;
use super::numbers;
use super::regex;
use super::frames;
use super::image;
use super::process;
use super::strings;
use super::todo;
use crate::vm::NativeFn;

//. object Args
//. has[at|name]: returns true if there is an argument at position #at or with name #name
//. Args(): returns an new arguments object representing what you passed in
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
    ("each", None),
    ("map", None),
    ("find", None),
    ("reduce", None),
    ("filter", None),
    ("flatten", None),
    ("join", None),
    ("invoke", Some(kinds::args_invoke)),
];

pub const ARGS_STATICS: &[(&str, Option<NativeFn>)] = &[
    ("from", Some(kinds::args_from)),
];

//. object MutableList: a mutable list, made by `List.mutable(1, 2)` or `[1, 2].mutable`
//. #toList gives an immutable #List of it; `Array` is its old name, deprecated
//. filter, sort, reverse and randomize change it in place and return it; map, slice and
//. flatten give a new list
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
    ("each", None),
    ("map", None),
    ("find", None),
    ("filter", None),
    ("filterInPlace", None),
    ("reduce", None),
    ("min", None),
    ("max", None),
    ("sum", None),
    ("mean", None),
    ("median", None),
    ("sort", None),
    ("sortInPlace", None),
    ("randomize", None),
    ("randomizeInPlace", None),
    ("flatten", None),
    ("join", None),
    ("any", None),
    ("all", None),
    ("count", None),
    ("isEmpty", None),
    ("toString", None),
    ("indexOf", None),
];

pub const MUTABLELIST_STATICS: &[(&str, Option<NativeFn>)] = &[
    ("new", Some(kinds::array_new)),
];

// BLazy
pub const K_BLAZY: &[(&str, Option<NativeFn>)] = &[
    ("call", Some(functions::lazy_call)),
];

// BLazyData
pub const K_BLAZYDATA: &[(&str, Option<NativeFn>)] = &[
    ("call", Some(functions::lazy_call)),
];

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

//. object Frame: a context for executing code, like from eval
pub const K_FRAME: &[(&str, Option<NativeFn>)] = &[
    ("run", Some(frames::frame_run)),
    ("size", Some(frames::frame_size)),
    ("get", Some(frames::frame_get)),
    ("locals", Some(frames::frame_locals)),
    ("allStored", Some(frames::frame_all_stored)),
];

//. object Bytes: an immutable list of bytes, numbers from 0 to 255, compared by value
//. `Bytes(0x48, "i", [1, 2])` takes numbers, text (as utf8), lists and other bytes; `"€".toBytes`
//. gives the bytes of a #String, and `String(b)` reads bytes as utf8 text; `b[1]` is the first byte,
//. `b[2:3]` a slice; `.mutable` gives a #MutableBytes. `Bin` is its old name, deprecated.
//. `+` with Bytes or MutableBytes on either side is Bytes(a, b)
//. > Bytes(0xE2, 0x82, 0xAC) == "€".toBytes
//. > Bytes("hi") + "!" + 10 == Bytes("hi!\n")
//. > String(Bytes(104, 105)) == "hi"
//. Bytes(*values): the bytes of all values: numbers from 0 to 255, Strings (as utf8), Bytes,
//. MutableBytes, Buffers (read empty) and lists of those, nested too; nulls add nothing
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
    ("each", None),
    ("map", None),
    ("reduce", None),
    ("random", None),
    ("any", None),
    ("all", None),
    ("count", None),
    ("isEmpty", None),
    ("indexOf", None),
];

pub const BYTES_STATICS: &[(&str, Option<NativeFn>)] = &[
    ("mutable", Some(buffers::bytes_mutable_new)),
];

//. object Buffer: a mutable object containing bytes to which you can write and read from
//. while reading the buffer temporarily keeps the read bytes until any write operation
pub const K_BUFFER: &[(&str, Option<NativeFn>)] = &[
    ("size", Some(kinds::buffer_size)),
    ("compact", Some(buffers::compact)),
    ("clear", Some(buffers::clear)),
    ("rewind", Some(buffers::rewind)),
    ("read", Some(buffers::read)),
    ("readString", Some(buffers::read_string)),
    ("readByte", Some(buffers::read_byte)),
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

//. object Object: contains some utility methods to deal with value objects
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
    ("each", None),
    ("map", None),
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

// Child
pub const K_CHILD: &[(&str, Option<NativeFn>)] = &[
    ("isRunning", Some(process::child_running)),
    ("wait", Some(process::child_wait)),
    ("in", Some(process::child_in)),
    ("out", Some(process::child_out)),
    ("err", Some(process::child_err)),
];

// Graphics
pub const GRAPHICS: &[(&str, Option<NativeFn>)] = &[
    ("width", Some(todo)), // _graphics_width
    ("height", Some(todo)), // _graphics_height
    ("save", Some(todo)), // _save
    ("restore", Some(todo)), // _restore
    ("setOperator", Some(todo)), // _setOperator
    ("setFillRule", Some(todo)), // _setFillRule
    ("setLineCap", Some(todo)), // _setLineCap
    ("setLineJoin", Some(todo)), // _setLineJoin
    ("setLineWidth", Some(todo)), // _setLineWidth
    ("setMiterLimit", Some(todo)), // _setMiterLimit
    ("clip", Some(todo)), // _clip
    ("resetClip", Some(todo)), // _resetClip
    ("color", Some(todo)), // _color
    ("fill", Some(todo)), // _fill
    ("stroke", Some(todo)), // _stroke
    ("newPath", Some(todo)), // _newPath
    ("closePath", Some(todo)), // _closePath
    ("moveTo", Some(todo)), // _moveTo
    ("lineTo", Some(todo)), // _lineTo
    ("curveTo", Some(todo)), // _curveTo
    ("moveToRel", Some(todo)), // _moveToRel
    ("lineToRel", Some(todo)), // _lineToRel
    ("curveToRel", Some(todo)), // _curveToRel
    ("arc", Some(todo)), // _arc
    ("rectangle", Some(todo)), // _rectangle
    ("text", Some(todo)), // _text
    ("translate", Some(todo)), // _translate
    ("scale", Some(todo)), // _scale
    ("rotate", Some(todo)), // _rotate
    ("setFont", Some(todo)), // _setFont
    ("fillText", Some(todo)), // _fillText
    ("flush", Some(todo)), // _flush
    ("image", Some(todo)), // _image
    ("toJSON", Some(todo)), // _graphics_toJSON
    ("toHTML", None),
    ("writeHTML", None),
];

pub const GRAPHICS_STATICS: &[(&str, Option<NativeFn>)] = &[
    ("new", Some(todo)), // _Graphics_new
];

//. object Image: pixels to set, to draw with #Graphics.image, or to write as a PNG. Coordinates start
//. at 0, 0 top left. In the live editor hovering one shows it.
//. > img = Image.new(3, 2); img.set(0, 0, "red"); img.set(2, 1, 0, 0, 1)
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

//. object MutableMap: a mutable map from keys to values, made by `Map.mutable(default=0)` or
//. `[a=1].mutable`; #toMap gives an immutable #Map of it; `HashMap` is its old name, deprecated
//. filter changes it in place and returns it; its keys are in hash order, so sort gives a
//. new #Map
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
    ("toMap", Some(maps::mmap_to_map)),
    ("toObject", Some(maps::mmap_to_object)),
    ("each", Some(maps::mmap_each)),
    ("map", None),
    ("filter", None),
    ("filterInPlace", None),
    ("any", None),
    ("all", None),
    ("count", None),
    ("isEmpty", None),
    ("toString", None),
    ("find", None),
    ("reduce", None),
    ("min", None),
    ("max", None),
    ("sort", None),
    ("toList", None),
];

pub const MUTABLEMAP_STATICS: &[(&str, Option<NativeFn>)] = &[
    ("new", Some(maps::map_mutable_new)),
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
    ("each", None),
    ("map", None),
    ("reduce", None),
];

pub const IDENTITYSET_STATICS: &[(&str, Option<NativeFn>)] = &[
    ("new", Some(sets::idset_new)),
];

//. object List: a list containing elements, immutable
//. `[1, 2, 3]` is a #List literal, `[]` the empty list; `list.mutable` gives a #MutableList
//. List(*values): a #List of the values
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
    ("join", None),
    ("random", None),
    ("each", None),
    ("find", None),
    ("filter", None),
    ("map", None),
    ("reduce", None),
    ("min", None),
    ("max", None),
    ("sum", None),
    ("mean", None),
    ("median", None),
    ("sort", None),
    ("randomize", None),
    ("any", None),
    ("all", None),
    ("count", None),
    ("isEmpty", None),
    ("toString", None),
    ("indexOf", None),
];

pub const LIST_STATICS: &[(&str, Option<NativeFn>)] = &[
    ("mutable", Some(lists::list_mutable_new)),
];

//. object Map: an immutable map from keys to values, its entries in the order they were added
//. keys are compared by value: 1 and 1.0 are the same key, and so are [1, 2] and another [1, 2]
//. `[a=1, 2="two", "x y"=3]` is a #Map literal, `[=]` the empty map; `map.mutable` gives a
//. #MutableMap
//. Map(*maps, **entries): a #Map of the named arguments and the entries of each argument: a
//. #Map, #Object, #HashMap or [key, value] #List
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
    ("each", None),
    ("map", None),
    ("filter", None),
    ("setAll", None),
    ("any", None),
    ("all", None),
    ("count", None),
    ("isEmpty", None),
    ("toString", None),
    ("find", None),
    ("reduce", None),
    ("min", None),
    ("max", None),
    ("sort", None),
    ("toList", None),
    ("first", None),
    ("last", None),
];

pub const MAP_STATICS: &[(&str, Option<NativeFn>)] = &[
    ("mutable", Some(maps::map_mutable_new)),
];

//. object MutableBytes: bytes that can change, made by `Bytes.mutable(1, 2)` or `bytes.mutable`;
//. compared by identity, like a #MutableList; `b[1] = 0xFF` sets a byte, #add adds bytes at the end
//. methods it shares with #Bytes give #Bytes (`slice`, `reverse`); `toBytes` gives all of them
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
    ("each", None),
    ("map", None),
    ("reduce", None),
    ("random", None),
    ("any", None),
    ("all", None),
    ("count", None),
    ("isEmpty", None),
    ("indexOf", None),
    ("set", Some(buffers::mb_set)),
    ("add", Some(buffers::mb_add)),
    ("insert", Some(buffers::mb_insert)),
    ("remove", Some(buffers::mb_remove)),
    ("splice", Some(buffers::mb_splice)),
    ("pop", Some(buffers::mb_pop)),
    ("clear", Some(buffers::mb_clear)),
    ("reverseInPlace", Some(buffers::mb_reverse_in_place)),
];

//. object MutableSet: a mutable set of values, in the order they were added
//. made by `Set.mutable(1, 2)` or `Set(1, 2).mutable`; #toSet gives an immutable #Set of it
//. filter, sort, union, intersect and difference change it in place and return it; the
//. operators `|`, `&` and `-` give a new set, so `s |= other` works on a Set and a MutableSet
pub const MUTABLESET: &[(&str, Option<NativeFn>)] = &[
    ("size", Some(sets::mset_size)),
    ("has", Some(sets::mset_has)),
    ("find", Some(sets::mset_find)),
    ("indexOf", Some(sets::mset_find)),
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
    ("each", None),
    ("map", None),
    ("reduce", None),
    ("filter", None),
    ("filterInPlace", None),
    ("sort", None),
    ("sortInPlace", None),
    ("min", None),
    ("max", None),
    ("sum", None),
    ("mean", None),
    ("median", None),
    ("join", None),
    ("first", None),
    ("last", None),
    ("any", None),
    ("all", None),
    ("count", None),
    ("isEmpty", None),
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
    ("times", None),
    ("to", None),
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

//. object Float: a binary floating point number (a double); only made when asked for: Float(x)
//. Float(x): x as a Float; x can be a number or a String; `1.5f` is a Float literal
//. a Float prints plain (`print 1.5f` writes 1.5), and as code in collections and repr: `[1.5f]`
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

//. object Decimal: an exact decimal number, like 0.1 or 2.50, its digits after the point are its
//. precision; results of operations keep the digits of the most precise number, and are exact up
//. to the precision of the task (6 by default, see Decimal.precision), beyond that rounded
//. Decimal(x, digits, rounding): x as an exact number; a Float becomes the shortest decimal that
//. reads as it, with digits it is rounded to that many digits after the point (see round)
//. > Decimal(Float(0.1)) == 0.1
//. > Decimal(1, 2) == 1.00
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

//. object Regex: create posix compatible regular expressions to match strings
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

//. object Match: a #Regex result
pub const K_MATCH: &[(&str, Option<NativeFn>)] = &[
    ("main", Some(regex::match_main)),
    ("size", Some(regex::match_size)),
    ("get", Some(regex::match_get)),
    ("group", Some(regex::match_group)),
    ("toString", Some(regex::match_to_string)),
];

//. object Set: an immutable set of values, in the order they were added
//. two values that are == are the same element: 1 and 1.0, or [1, 2] and another [1, 2]
//. `[|1, 2, 3|]` is a #Set literal, `[||]` the empty set; mutable values cannot be in a set
//. `a | b`, `a & b` and `a - b` are the #union, #intersect and #difference of two sets
//. Set(*values): a #Set of the values, the first of equal ones kept
//. > Set(1, 2, 1).size == 2
//. > Set(1, 2) == [|1, 2|]
pub const SET: &[(&str, Option<NativeFn>)] = &[
    ("hash", Some(sets::hash)),
    ("size", Some(sets::set_size)),
    ("has", Some(sets::set_has)),
    ("find", Some(sets::set_find)),
    ("indexOf", Some(sets::set_find)),
    ("call", Some(sets::set_find)),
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
    ("each", None),
    ("map", None),
    ("reduce", None),
    ("filter", None),
    ("sort", None),
    ("min", None),
    ("max", None),
    ("sum", None),
    ("mean", None),
    ("median", None),
    ("join", None),
    ("first", None),
    ("last", None),
    ("addAll", None),
    ("any", None),
    ("all", None),
    ("count", None),
    ("isEmpty", None),
    ("toString", None),
    ("subsetOf", None),
    ("disjoint", None),
];

pub const SET_STATICS: &[(&str, Option<NativeFn>)] = &[
    ("mutable", Some(sets::set_mutable_new)),
];

//. object String: represents a series of characters
//. "+"(other): concatenate the string and toString(other) together, returning a new string
//. "*"(n): returns a new string, with the string repeated n times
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
    ("times", None),
    ("each", None),
    ("map", None),
    ("random", None),
    ("split", None),
    ("replace", None),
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

// WeakMap
pub const WEAKMAP: &[(&str, Option<NativeFn>)] = &[
    ("get", Some(todo)), // _weakmap_get
    ("call", Some(todo)), // _weakmap_get
    ("set", Some(todo)), // _weakmap_set
    ("del", Some(todo)), // _weakmap_del
];

pub const WEAKMAP_STATICS: &[(&str, Option<NativeFn>)] = &[
    ("new", Some(todo)), // _WeakMap_new
];
