# What a terminal sends and shows, for the line editor of the repl (modules/commandline.tl): the keys in the
# bytes it sends, and where the characters of a line end up on the screen.

ESC = 27

# the keys of an escape sequence: by its last character, or for one that ends in `~` by its number
finals = ["A"="up", "B"="down", "C"="right", "D"="left", "F"="end", "H"="home"]
tildes = ["1"="home", "3"="delete", "4"="end", "7"="home", "8"="end",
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

# next(bytes, at, pasting=false): the key at position `at` of the bytes a terminal sent, the position after it,
# and the text if the key is "text": all characters up to the next other key. The key is "" for what means
# nothing here, and null when its other bytes have not arrived yet. In a paste only text, enter, tab and its
# end count
next = bytes, at, pasting(=false) ->
    byte = bytes[at]
    if byte == ESC:
        key, after = escape(bytes, at)
        known = { not pasting or key == null or key == "pasted" }: key
                {                                               }: ""
        return known, after, ""
    # a new line of windows is one enter
    if byte == 13 and bytes[at + 1] == 10: return "enter", at + 2, ""
    if byte < 32 or byte == 127:
        key = controls.get(byte, "")
        known = { not pasting or key == "enter" or key == "tab" }: key
                {                                               }: ""
        return known, at + 1, ""
    var $to = at
    while $to < bytes.size and bytes[$to + 1] >= 32 and bytes[$to + 1] != 127: $to += 1
    to = { $to == bytes.size }: wholeUtf8(bytes, at, $to)
         {                   }: $to
    if to < at: return null, at, ""
    # bytes that are no utf8 are left out
    return "text", to + 1, String(bytes[at:to]).replace("\u{FFFD}", "")

# the keys in what a terminal sends, read by read
mutable class Input():
    var rest = Bytes()      # what is not handled yet: a key of which bytes are missing, or an unfinished paste
    var pasting = false

    # the keys of `rest`, as [key, text]; a tab in a paste is text
    _take = keys ->
        var $at = 1
        while $at <= rest.size:
            key, after, text = next(rest, $at, pasting)
            if key == null: break
            $at = after
            if key == "pasted": pasting = false
            if key == "tab" and pasting:
                keys.add(["text", "    "])
                continue
            if key != "" and key != "paste" and key != "pasted": keys.add([key, text])
            if key == "paste":
                pasting = true
                # all of a paste is read before its first line runs, that can take what comes after it
                if not rest[$at:].find(PASTE_END): break
        rest = rest[$at:]

    # read(bytes, late): the keys there are with these bytes. late: they came some time after the ones before,
    # so an escape sequence that is not complete was the escape key, and a paste ended without its mark
    read = bytes, late ->
        keys = List.mutable
        if pasting and bytes.size > 0 and bytes.all((b -> b == 3 or b == 4)):
            pasting = false
            rest = Bytes()
            return [["quit", ""]]
        if pasting and late and not (rest + bytes).find(PASTE_END):
            _take(keys)
            pasting = false
        else if late and not pasting and rest[1] == ESC: rest = Bytes()
        rest = rest + bytes
        if not pasting or rest.find(PASTE_END): _take(keys)
        keys.toList

# a new Input (`termkeys.Input()` without arguments would give the class)
input = -> Input()

# ---- columns ----

# the code points of a table like "300-36F 483" as pairs, from low to high
ranges = text ->
    text.replace("\n", " ").split.map: r ->
        ends = r.split("-").map(h -> Number("0x" + h))
        [ends[1], ends[-1]]

# characters that take no column (combining marks, joiners) and those that take two (east asian ones, emoji):
# unicode 17 as Python's unicodedata has it, a range goes on over code points without a character
zeroWidth = ranges("""
    300-36F 483-489 591-5BD 5BF 5C1-5C2 5C4-5C5 5C7 610-61A 61C 64B-65F 670 6D6-6DC 6DF-6E4 6E7-6E8
    6EA-6ED 711 730-74A 7A6-7B0 7EB-7F3 7FD 816-819 81B-823 825-827 829-82D 859-85B 897-89F 8CA-8E1
    8E3-902 93A 93C 941-948 94D 951-957 962-963 981 9BC 9C1-9C4 9CD 9E2-9E3 9FE-A02 A3C A41-A51 A70-A71
    A75 A81-A82 ABC AC1-AC8 ACD AE2-AE3 AFA-B01 B3C B3F B41-B44 B4D-B56 B62-B63 B82 BC0 BCD C00 C04 C3C
    C3E-C40 C46-C56 C62-C63 C81 CBC CBF CC6 CCC-CCD CE2-CE3 D00-D01 D3B-D3C D41-D44 D4D D62-D63 D81 DCA
    DD2-DD6 E31 E34-E3A E47-E4E EB1 EB4-EBC EC8-ECE F18-F19 F35 F37 F39 F71-F7E F80-F84 F86-F87 F8D-FBC
    FC6 102D-1030 1032-1037 1039-103A 103D-103E 1058-1059 105E-1060 1071-1074 1082 1085-1086 108D 109D
    1160-11FF 135D-135F 1712-1714 1732-1733 1752-1753 1772-1773 17B4-17B5 17B7-17BD 17C6 17C9-17D3 17DD
    180B-180F 1885-1886 18A9 1920-1922 1927-1928 1932 1939-193B 1A17-1A18 1A1B 1A56 1A58-1A60 1A62
    1A65-1A6C 1A73-1A7F 1AB0-1B03 1B34 1B36-1B3A 1B3C 1B42 1B6B-1B73 1B80-1B81 1BA2-1BA5 1BA8-1BA9
    1BAB-1BAD 1BE6 1BE8-1BE9 1BED 1BEF-1BF1 1C2C-1C33 1C36-1C37 1CD0-1CD2 1CD4-1CE0 1CE2-1CE8 1CED 1CF4
    1CF8-1CF9 1DC0-1DFF 200B-200F 202A-202E 2060-206F 20D0-20F0 2CEF-2CF1 2D7F 2DE0-2DFF 302A-302D
    3099-309A A66F-A672 A674-A67D A69E-A69F A6F0-A6F1 A802 A806 A80B A825-A826 A82C A8C4-A8C5 A8E0-A8F1
    A8FF A926-A92D A947-A951 A980-A982 A9B3 A9B6-A9B9 A9BC-A9BD A9E5 AA29-AA2E AA31-AA32 AA35-AA36 AA43
    AA4C AA7C AAB0 AAB2-AAB4 AAB7-AAB8 AABE-AABF AAC1 AAEC-AAED AAF6 ABE5 ABE8 ABED FB1E FE00-FE0F
    FE20-FE2F FEFF FFF9-FFFB 101FD 102E0 10376-1037A 10A01-10A0F 10A38-10A3F 10AE5-10AE6 10D24-10D27
    10D69-10D6D 10EAB-10EAC 10EFA-10EFF 10F46-10F50 10F82-10F85 11001 11038-11046 11070 11073-11074
    1107F-11081 110B3-110B6 110B9-110BA 110C2 11100-11102 11127-1112B 1112D-11134 11173 11180-11181
    111B6-111BE 111C9-111CC 111CF 1122F-11231 11234 11236-11237 1123E 11241 112DF 112E3-112EA 11300-11301
    1133B-1133C 11340 11366-11374 113BB-113C0 113CE 113D0 113D2 113E1-113E2 11438-1143F 11442-11444 11446
    1145E 114B3-114B8 114BA 114BF-114C0 114C2-114C3 115B2-115B5 115BC-115BD 115BF-115C0 115DC-115DD
    11633-1163A 1163D 1163F-11640 116AB 116AD 116B0-116B5 116B7 1171D 1171F 11722-11725 11727-1172B
    1182F-11837 11839-1183A 1193B-1193C 1193E 11943 119D4-119DB 119E0 11A01-11A0A 11A33-11A38 11A3B-11A3E
    11A47 11A51-11A56 11A59-11A5B 11A8A-11A96 11A98-11A99 11B60 11B62-11B64 11B66 11C30-11C3D 11C3F
    11C92-11CA7 11CAA-11CB0 11CB2-11CB3 11CB5-11CB6 11D31-11D45 11D47 11D90-11D91 11D95 11D97 11EF3-11EF4
    11F00-11F01 11F36-11F3A 11F40 11F42 11F5A 13430-13440 13447-13455 1611E-16129 1612D-1612F 16AF0-16AF4
    16B30-16B36 16F4F 16F8F-16F92 16FE4 1BC9D-1BC9E 1BCA0-1BCA3 1CF00-1CF46 1D167-1D169 1D173-1D182
    1D185-1D18B 1D1AA-1D1AD 1D242-1D244 1DA00-1DA36 1DA3B-1DA6C 1DA75 1DA84 1DA9B-1DAAF 1E000-1E02A 1E08F
    1E130-1E136 1E2AE 1E2EC-1E2EF 1E4EC-1E4EF 1E5EE-1E5EF 1E6E3 1E6E6 1E6EE-1E6EF 1E6F5 1E8D0-1E8D6
    1E944-1E94A E0001-E01EF
    """)
doubleWidth = ranges("""
    1100-115F 231A-231B 2329-232A 23E9-23EC 23F0 23F3 25FD-25FE 2614-2615 2630-2637 2648-2653 267F
    268A-268F 2693 26A1 26AA-26AB 26BD-26BE 26C4-26C5 26CE 26D4 26EA 26F2-26F3 26F5 26FA 26FD 2705
    270A-270B 2728 274C 274E 2753-2755 2757 2795-2797 27B0 27BF 2B1B-2B1C 2B50 2B55 2E80-3029 302E-303E
    3041-3096 309B-3247 3250-A4C6 A960-A97C AC00-D7A3 F900-FAFF FE10-FE19 FE30-FE6B FF01-FF60 FFE0-FFE6
    16FE0-16FE3 16FF0-1B2FB 1D300-1D376 1F004 1F0CF 1F18E 1F191-1F19A 1F200-1F320 1F32D-1F335 1F337-1F37C
    1F37E-1F393 1F3A0-1F3CA 1F3CF-1F3D3 1F3E0-1F3F0 1F3F4 1F3F8-1F43E 1F440 1F442-1F4FC 1F4FF-1F53D
    1F54B-1F54E 1F550-1F567 1F57A 1F595-1F596 1F5A4 1F5FB-1F64F 1F680-1F6C5 1F6CC 1F6D0-1F6D2 1F6D5-1F6DF
    1F6EB-1F6EC 1F6F4-1F6FC 1F7E0-1F7F0 1F90C-1F93A 1F93C-1F945 1F947-1F9FF 1FA70-1FAF8 20000-3FFFD
    """)

inRanges = code, ranges ->
    var $from = 1
    var $to = ranges.size
    while $from <= $to:
        mid = ($from + $to) // 2
        r = ranges[mid]
        if code < r[1]: $to = mid - 1; continue
        if code <= r[2]: return true
        $from = mid + 1
    false

# charWidth(char): how many columns it takes, 0, 1 or 2
charWidth = char ->
    code = char.code
    { code < 0x300                }: 1
    { inRanges(code, zeroWidth)   }: 0
    { inRanges(code, doubleWidth) }: 2
    {                             }: 1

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

{{ next, input, charWidth, position, PASTE_ON, PASTE_OFF }}
