# What a terminal sends and shows, for the line editor of the repl (modules/commandline.tl): the keys in the
# bytes it sends, and where the characters of a line end up on the screen.

ESC = 27

# the keys of an escape sequence: by its last character, or for one that ends in `~` by its number
finals = ["A"="up", "B"="down", "C"="right", "D"="left", "F"="end", "H"="home"]
tildes = ["1"="home", "3"="delete", "4"="end", "5"="pageup", "6"="pagedown", "7"="home", "8"="end",
    "200"="paste", "201"="pasted"]
# around pasted text, from a terminal that was asked to with PASTE_ON
PASTE_ON = Bytes(ESC, "[?2004h")
PASTE_OFF = Bytes(ESC, "[?2004l")
PASTE_END = Bytes(ESC, "[201~")
controls = [3="quit", 4="quit", 9="tab", 10="enter", 13="enter", 127="backspace"]

# how many bytes the utf8 character starting with this byte has, 0 if none starts with it
utf8Length = byte ->
    { byte < 0x80                   }: 1
    { byte >= 0xC2 and byte <= 0xDF }: 2
    { byte >= 0xE0 and byte <= 0xEF }: 3
    { byte >= 0xF0 and byte <= 0xF4 }: 4
    {                               }: 0

# where the part of bytes[from:to] ends that has no character cut short at its end
wholeUtf8 = bytes, from, to ->
    var $at = to
    while $at >= from and $at > to - 3:
        byte = bytes[$at]
        if byte >= 0xC0:
            if utf8Length(byte) > to - $at + 1: return $at - 1
            return to
        if byte < 0x80: return to
        $at -= 1
    to

# the key of the escape sequence at `at`, and the position after it, or null if it is not all there
escape = bytes, at ->
    size = bytes.size
    if at == size: return null, at
    intro = bytes[at + 1]
    # the escape key, or alt and a key: that key counts
    if intro != 91 and intro != 79: return "", at + 1
    var $at = at + 2
    # ESC O has one character after it, ESC [ first parameters (0-9:;<=>?) and others (space to /)
    if intro == 91:
        # the linux console sends ESC [ [ A for F1
        if $at <= size and bytes[$at] == 91: $at += 1
        while $at <= size and bytes[$at] >= 32 and bytes[$at] < 64: $at += 1
    if $at > size: return null, at
    final = bytes[$at]
    # not a sequence after all
    if final < 64 or final > 126: return "", $at
    if bytes[at + 2] == 91: return "", $at + 1
    params = String(bytes[at + 2:$at - 1])
    key = { final == 126 }: tildes.get(params.split(";")[1] or "", "")
          {              }: finals.get(final.toChar, "")
    return key, $at + 1

# next(bytes, at): the key at position `at` of the bytes a terminal sent, the position after it, and the text
# if the key is "text": all characters up to the next other key. The key is "" for what means nothing here,
# and null when its other bytes have not arrived yet
next = bytes, at ->
    byte = bytes[at]
    if byte == ESC:
        key, after = escape(bytes, at)
        return key, after, ""
    if byte < 32 or byte == 127: return controls.get(byte, ""), at + 1, ""
    var $to = at
    while $to < bytes.size and bytes[$to + 1] >= 32 and bytes[$to + 1] != 127: $to += 1
    to = { $to == bytes.size }: wholeUtf8(bytes, at, $to)
         {                   }: $to
    if to < at: return null, at, ""
    # bytes that are no utf8 are left out
    return "text", to + 1, String(bytes[at:to]).replace("\u{FFFD}", "")

# ---- columns ----

# characters that take no column: combining marks, joiners, variation selectors
zeroWidth = [[0x300, 0x36F], [0x483, 0x489], [0x591, 0x5BD], [0x610, 0x61A], [0x64B, 0x65F], [0x1AB0, 0x1AFF],
    [0x1DC0, 0x1DFF], [0x200B, 0x200F], [0x20D0, 0x20FF], [0x302A, 0x302D], [0x3099, 0x309A], [0xFE00, 0xFE0F],
    [0xFE20, 0xFE2F], [0xE0100, 0xE01EF]]
# and that take two: east asian ones and emoji
doubleWidth = [[0x1100, 0x115F], [0x231A, 0x231B], [0x23E9, 0x23EC], [0x23F0, 0x23F0], [0x23F3, 0x23F3],
    [0x25FD, 0x25FE], [0x2614, 0x2615], [0x2648, 0x2653], [0x267F, 0x267F], [0x2693, 0x2693], [0x26A1, 0x26A1],
    [0x26AA, 0x26AB], [0x26BD, 0x26BE], [0x26C4, 0x26C5], [0x26CE, 0x26CE], [0x26D4, 0x26D4], [0x26EA, 0x26EA],
    [0x26F2, 0x26F3], [0x26F5, 0x26F5], [0x26FA, 0x26FA], [0x26FD, 0x26FD], [0x2705, 0x2705], [0x270A, 0x270B],
    [0x2728, 0x2728], [0x274C, 0x274C], [0x274E, 0x274E], [0x2753, 0x2755], [0x2757, 0x2757], [0x2795, 0x2797],
    [0x27B0, 0x27B0], [0x27BF, 0x27BF], [0x2B1B, 0x2B1C], [0x2B50, 0x2B50], [0x2B55, 0x2B55], [0x2E80, 0x303E],
    [0x3041, 0xA4C6], [0xA960, 0xA97C], [0xAC00, 0xD7A3], [0xF900, 0xFAD9], [0xFE10, 0xFE19], [0xFE30, 0xFE6B],
    [0xFF01, 0xFF60], [0xFFE0, 0xFFE6], [0x1F18E, 0x1F18E], [0x1F191, 0x1F19A], [0x1F200, 0x1F265],
    [0x1F300, 0x1F320], [0x1F32D, 0x1F335], [0x1F337, 0x1F37C], [0x1F37E, 0x1F393], [0x1F3A0, 0x1F3CA],
    [0x1F3CF, 0x1F3D3], [0x1F3E0, 0x1F3F0], [0x1F3F4, 0x1F3F4], [0x1F3F8, 0x1F43E], [0x1F440, 0x1F440],
    [0x1F442, 0x1F4FC], [0x1F4FF, 0x1F53D], [0x1F54B, 0x1F54E], [0x1F550, 0x1F567], [0x1F57A, 0x1F57A],
    [0x1F595, 0x1F596], [0x1F5A4, 0x1F5A4], [0x1F5FB, 0x1F64F], [0x1F680, 0x1F6C5], [0x1F6CC, 0x1F6CC],
    [0x1F6D0, 0x1F6D2], [0x1F6D5, 0x1F6DF], [0x1F6EB, 0x1F6EC], [0x1F6F4, 0x1F6FC], [0x1F7E0, 0x1F7F0],
    [0x1F90C, 0x1F93A], [0x1F93C, 0x1F945], [0x1F947, 0x1F9FF], [0x1FA70, 0x1FAFF], [0x20000, 0x3FFFD]]

inRanges = code, ranges ->
    ranges.each: r ->
        if code < r[1]: return false
        if code <= r[2]: return true
    false

# charWidth(char): how many columns it takes, 0, 1 or 2
charWidth = char ->
    code = char.code
    { code < 0x300                 }: 1
    { inRanges(code, zeroWidth)    }: 0
    { inRanges(code, doubleWidth)  }: 2
    {                              }: 1

# position(text, width, row=0, col=0): the row and column, from 0, after writing text from there, on a screen
# of width columns. A row that is just full counts as the start of the next one
position = text, width, row(=0), col(=0) ->
    if text.byteSize == text.size:
        at = row * width + col + text.size
        return at // width, at % width
    var $row = row
    var $col = col
    text.each: c ->
        w = charWidth(c)
        # a wide character does not fit in the last column
        if $col + w > width: $row += 1; $col = 0
        $col += w
        if $col >= width and w > 0: $row += 1; $col = 0
    return $row, $col

{{ next, charWidth, position, PASTE_ON, PASTE_OFF, PASTE_END }}
