// Time and dates: localtime, gmtime, time(object), strftime and strptime.
//
// A time object has the fields of a C struct tm: sec, min, hour, mday, month (from 0), year (since
// 1900), wday (from Sunday, 0), yday (from 0), isdst, zone and gmtoff. strftime and strptime are
// done here, as the C library does them in its "C" locale, so they work the same in the browser.
// The local timezone comes from the C library (localtime_r and mktime) on unix; in wasm local time
// is UTC.

use crate::args::Args;
use crate::collections::Object;
use crate::heap::{gc, Gc};
use crate::number;
use crate::value::{sym, Value};
use crate::vm::{Flow, Vm};

pub fn install(vm: &mut Vm) {
    vm.natives(&[
        ("localtime", localtime),
        ("gmtime", gmtime),
        ("strftime", strftime),
        ("strptime", strptime),
    ]);
}

/// the fields of a C struct tm
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tm {
    pub sec: i64,
    pub min: i64,
    pub hour: i64,
    pub mday: i64,
    pub mon: i64,
    pub year: i64,
    pub wday: i64,
    pub yday: i64,
    pub isdst: i64,
    pub zone: Option<String>,
    pub gmtoff: i64,
}

impl Tm {
    pub fn to_value(&self) -> Value {
        let int = |n: i64| Value::Int(n);
        Value::Object(Object::from_pairs(vec![
            (sym("sec"), int(self.sec)),
            (sym("min"), int(self.min)),
            (sym("hour"), int(self.hour)),
            (sym("month"), int(self.mon)),
            (sym("year"), int(self.year)),
            (sym("wday"), int(self.wday)),
            (sym("mday"), int(self.mday)),
            (sym("yday"), int(self.yday)),
            (sym("isdst"), int(self.isdst)),
            (sym("zone"), self.zone.as_ref().map(|z| Value::string(z.clone())).unwrap_or(Value::Null)),
            (sym("gmtoff"), int(self.gmtoff)),
        ]))
    }

    /// as object_to_tm: a missing or non-number field is 0
    pub fn from_object(o: &Object) -> Tm {
        let int = |k: &str| match o.get_str(k) {
            Some(v @ (Value::Int(_) | Value::Float(_) | Value::Dec(_) | Value::Big(_))) => number::to_i64(&v),
            Some(Value::Bool(true)) => 1,
            _ => 0,
        };
        Tm {
            sec: int("sec"),
            min: int("min"),
            hour: int("hour"),
            mday: int("mday"),
            mon: int("month"),
            year: int("year"),
            wday: int("wday"),
            yday: int("yday"),
            isdst: int("isdst"),
            zone: match o.get_str("zone") {
                Some(Value::Str(s)) => Some(s.as_str().to_string()),
                _ => None,
            },
            gmtoff: int("gmtoff"),
        }
    }
}

// ---- calendar arithmetic (proleptic Gregorian, days since 1970-01-01) ----

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    // Howard Hinnant's days_from_civil; m from 1
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { yoe + era * 400 + 1 } else { yoe + era * 400 }, m, d)
}

fn is_leap(y: i64) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}

fn year_day(y: i64, m: i64, d: i64) -> i64 {
    days_from_civil(y, m, d) - days_from_civil(y, 1, 1)
}

/// a timestamp as UTC
pub fn utc(t: i64) -> Tm {
    let days = t.div_euclid(86400);
    let secs = t.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    Tm {
        sec: secs % 60,
        min: secs / 60 % 60,
        hour: secs / 3600,
        mday: d,
        mon: m - 1,
        year: y - 1900,
        wday: (days + 4).rem_euclid(7),
        yday: year_day(y, m, d),
        isdst: 0,
        zone: Some("UTC".into()),
        gmtoff: 0,
    }
}

/// the fields as UTC, normalized as mktime does (month 13 is January next year)
fn utc_timestamp(tm: &Tm) -> i64 {
    let y = tm.year + 1900 + tm.mon.div_euclid(12);
    let m = tm.mon.rem_euclid(12) + 1;
    (days_from_civil(y, m, 1) + tm.mday - 1) * 86400 + tm.hour * 3600 + tm.min * 60 + tm.sec
}

#[cfg(unix)]
mod libc_time {
    use super::Tm;

    fn from_libc(tm: &libc::tm) -> Tm {
        let zone = if tm.tm_zone.is_null() {
            None
        } else {
            Some(unsafe { std::ffi::CStr::from_ptr(tm.tm_zone) }.to_string_lossy().into_owned())
        };
        Tm {
            sec: tm.tm_sec as i64,
            min: tm.tm_min as i64,
            hour: tm.tm_hour as i64,
            mday: tm.tm_mday as i64,
            mon: tm.tm_mon as i64,
            year: tm.tm_year as i64,
            wday: tm.tm_wday as i64,
            yday: tm.tm_yday as i64,
            isdst: tm.tm_isdst as i64,
            zone,
            #[allow(clippy::unnecessary_cast, reason = "a c_long, which is an i32 on some platforms")]
            gmtoff: tm.tm_gmtoff as i64,
        }
    }

    pub fn local(t: i64) -> Tm {
        let time = t as libc::time_t;
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        unsafe { libc::localtime_r(&time, &mut tm) };
        from_libc(&tm)
    }

    pub fn utc(t: i64) -> Tm {
        let time = t as libc::time_t;
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        unsafe { libc::gmtime_r(&time, &mut tm) };
        from_libc(&tm)
    }

    pub fn mktime(from: &Tm) -> i64 {
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        tm.tm_sec = from.sec as _;
        tm.tm_min = from.min as _;
        tm.tm_hour = from.hour as _;
        tm.tm_mday = from.mday as _;
        tm.tm_mon = from.mon as _;
        tm.tm_year = from.year as _;
        tm.tm_wday = from.wday as _;
        tm.tm_yday = from.yday as _;
        tm.tm_isdst = from.isdst as _;
        tm.tm_gmtoff = from.gmtoff as _;
        unsafe { libc::mktime(&mut tm) as i64 }
    }
}

/// a timestamp in the local timezone
pub fn local(t: i64) -> Tm {
    #[cfg(unix)]
    return libc_time::local(t);
    #[cfg(not(unix))]
    return utc(t);
}

fn gm(t: i64) -> Tm {
    #[cfg(unix)]
    return libc_time::utc(t);
    #[cfg(not(unix))]
    return utc(t);
}

/// the timestamp of local time fields (mktime)
pub fn mktime(tm: &Tm) -> i64 {
    #[cfg(unix)]
    return libc_time::mktime(tm);
    #[cfg(not(unix))]
    return utc_timestamp(tm);
}

/// the timestamp of a time object: one that says its timezone, as gmtime, localtime and strptime with
/// %z give, is in that, any other in local time
fn timestamp_of(tm: &Tm) -> i64 {
    if tm.zone.is_some() || tm.gmtoff != 0 {
        return utc_timestamp(tm) - tm.gmtoff;
    }
    mktime(tm)
}

// ---- strftime, as the "C" locale does it ----

const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November",
    "December",
];

/// a day or month name; out of range is "?", as the C library writes it
fn name(names: &'static [&'static str], at: i64) -> &'static str {
    usize::try_from(at).ok().and_then(|i| names.get(i)).copied().unwrap_or("?")
}

/// the first 3 letters of a name
fn abbr(name: &'static str) -> &'static str {
    &name[..3.min(name.len())]
}

/// the ISO 8601 week-based year and week number
fn iso_week(tm: &Tm) -> (i64, i64) {
    let year = tm.year + 1900;
    let wday = (tm.wday + 6) % 7; // Monday 0
    let mut week = (tm.yday - wday + 10) / 7;
    if week < 1 {
        let prev = year - 1;
        let days = if is_leap(prev) { 366 } else { 365 };
        let yday = tm.yday + days;
        return (prev, (yday - wday + 10) / 7);
    }
    let days = if is_leap(year) { 366 } else { 365 };
    if week == 53 && tm.yday - wday + 3 >= days {
        return (year + 1, 1);
    }
    if week > 53 {
        week = 53;
    }
    (year, week)
}

pub fn format(fmt: &str, tm: &Tm) -> String {
    let mut out = String::new();
    let mut chars = fmt.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        // flags and modifiers the C library takes and that change nothing here
        while let Some('E' | 'O') = chars.peek() {
            chars.next();
        }
        let Some(d) = chars.next() else {
            out.push('%');
            break;
        };
        let year = tm.year + 1900;
        let h12 = if tm.hour % 12 == 0 { 12 } else { tm.hour % 12 };
        match d {
            'a' => out.push_str(abbr(name(&DAYS, tm.wday))),
            'A' => out.push_str(name(&DAYS, tm.wday)),
            'b' | 'h' => out.push_str(abbr(name(&MONTHS, tm.mon))),
            'B' => out.push_str(name(&MONTHS, tm.mon)),
            'c' => out.push_str(&format("%a %b %e %H:%M:%S %Y", tm)),
            'C' => out.push_str(&format!("{:02}", year.div_euclid(100))),
            'd' => out.push_str(&format!("{:02}", tm.mday)),
            'D' | 'x' => out.push_str(&format("%m/%d/%y", tm)),
            'e' => out.push_str(&format!("{:2}", tm.mday)),
            'F' => out.push_str(&format("%Y-%m-%d", tm)),
            'G' => out.push_str(&iso_week(tm).0.to_string()),
            'g' => out.push_str(&format!("{:02}", iso_week(tm).0.rem_euclid(100))),
            'H' => out.push_str(&format!("{:02}", tm.hour)),
            'I' => out.push_str(&format!("{:02}", h12)),
            'j' => out.push_str(&format!("{:03}", tm.yday + 1)),
            'k' => out.push_str(&format!("{:2}", tm.hour)),
            'l' => out.push_str(&format!("{:2}", h12)),
            'm' => out.push_str(&format!("{:02}", tm.mon + 1)),
            'M' => out.push_str(&format!("{:02}", tm.min)),
            'n' => out.push('\n'),
            'p' => out.push_str(if tm.hour < 12 { "AM" } else { "PM" }),
            'r' => out.push_str(&format("%I:%M:%S %p", tm)),
            'R' => out.push_str(&format("%H:%M", tm)),
            's' => out.push_str(&timestamp_of(tm).to_string()),
            'S' => out.push_str(&format!("{:02}", tm.sec)),
            't' => out.push('\t'),
            'T' | 'X' => out.push_str(&format("%H:%M:%S", tm)),
            'u' => out.push_str(&(if tm.wday == 0 { 7 } else { tm.wday }).to_string()),
            'U' => out.push_str(&format!("{:02}", (tm.yday + 7 - tm.wday) / 7)),
            'V' => out.push_str(&format!("{:02}", iso_week(tm).1)),
            'w' => out.push_str(&tm.wday.to_string()),
            'W' => out.push_str(&format!("{:02}", (tm.yday + 7 - (tm.wday + 6) % 7) / 7)),
            'y' => out.push_str(&format!("{:02}", year.rem_euclid(100))),
            'Y' => out.push_str(&year.to_string()),
            'z' => {
                let off = tm.gmtoff;
                let a = off.abs() / 60;
                out.push_str(&format!("{}{:02}{:02}", if off < 0 { '-' } else { '+' }, a / 60, a % 60));
            }
            'Z' => out.push_str(tm.zone.as_deref().unwrap_or("")),
            '%' => out.push('%'),
            '+' => out.push_str(&format("%a %b %e %H:%M:%S %Z %Y", tm)),
            // an unknown one is its letter, as macOS's C library writes it
            other => out.push(other),
        }
    }
    out
}

// ---- strptime ----

struct Scan<'a> {
    s: &'a [u8],
    at: usize,
}

impl Scan<'_> {
    fn spaces(&mut self) {
        while self.at < self.s.len() && self.s[self.at].is_ascii_whitespace() {
            self.at += 1;
        }
    }
    /// up to width digits, an optional sign first when signed
    fn number(&mut self, width: usize, signed: bool) -> Option<i64> {
        self.spaces();
        let mut neg = false;
        if signed && self.at < self.s.len() && (self.s[self.at] == b'-' || self.s[self.at] == b'+') {
            neg = self.s[self.at] == b'-';
            self.at += 1;
        }
        let start = self.at;
        let mut n: i64 = 0;
        while self.at < self.s.len() && self.at - start < width && self.s[self.at].is_ascii_digit() {
            n = n * 10 + (self.s[self.at] - b'0') as i64;
            self.at += 1;
        }
        if self.at == start {
            return None;
        }
        Some(if neg { -n } else { n })
    }
    fn range(&mut self, width: usize, lo: i64, hi: i64) -> Option<i64> {
        self.number(width, false).filter(|n| (lo..=hi).contains(n))
    }
    /// a full or 3 letter name, ignoring case; its index
    fn name(&mut self, names: &[&str]) -> Option<i64> {
        self.spaces();
        let rest = &self.s[self.at..];
        for (i, n) in names.iter().enumerate() {
            for len in [n.len(), 3] {
                if rest.len() >= len && rest[..len].eq_ignore_ascii_case(&n.as_bytes()[..len]) {
                    self.at += len;
                    return Some(i as i64);
                }
            }
        }
        None
    }
}

/// which fields strptime found
#[derive(Default)]
struct Have {
    year: bool,
    month: bool,
    mday: bool,
    yday: bool,
    wday: bool,
}

/// parse input by format; the fields found, and how many bytes of input it took
pub fn parse(fmt: &str, input: &str) -> Option<(Tm, usize)> {
    let mut tm = Tm::default();
    let mut sc = Scan { s: input.as_bytes(), at: 0 };
    let (mut century, mut year2, mut pm) = (None, None, None);
    let mut have = Have::default();
    if !parse_into(fmt, &mut sc, &mut tm, &mut century, &mut year2, &mut pm, &mut have) {
        return None;
    }
    if let Some(y) = year2 {
        tm.year = match century {
            Some(c) => c * 100 + y - 1900,
            None if y < 69 => y + 100,
            None => y,
        };
    } else if let Some(c) = century {
        tm.year = c * 100 - 1900;
    }
    if let Some(pm) = pm {
        tm.hour = tm.hour % 12 + if pm { 12 } else { 0 };
    }
    // what the C library (FreeBSD's, as on macOS) works out from what it has, given a year: the day
    // of the year from a month and day, then the month, day and weekday from the day of the year
    if have.year {
        let y = tm.year + 1900;
        if !have.yday && have.month && have.mday {
            tm.yday = year_day(y, tm.mon + 1, tm.mday);
            have.yday = true;
        }
        if have.yday {
            let days = days_from_civil(y, 1, 1) + tm.yday;
            let (_, m, d) = civil_from_days(days);
            if !have.month {
                tm.mon = m - 1;
            }
            if !have.mday {
                tm.mday = d;
            }
            if !have.wday {
                tm.wday = (days + 4).rem_euclid(7);
            }
        }
    }
    Some((tm, sc.at))
}

#[allow(clippy::too_many_arguments)]
fn parse_into(
    fmt: &str,
    sc: &mut Scan,
    tm: &mut Tm,
    century: &mut Option<i64>,
    year2: &mut Option<i64>,
    pm: &mut Option<bool>,
    have: &mut Have,
) -> bool {
    let f = fmt.as_bytes();
    let mut i = 0;
    while i < f.len() {
        let c = f[i];
        i += 1;
        if c.is_ascii_whitespace() {
            sc.spaces();
            continue;
        }
        if c != b'%' {
            if sc.at < sc.s.len() && sc.s[sc.at] == c {
                sc.at += 1;
                continue;
            }
            return false;
        }
        while i < f.len() && (f[i] == b'E' || f[i] == b'O') {
            i += 1;
        }
        let Some(&d) = f.get(i) else { return false };
        i += 1;
        let mut sub = |s: &str, sc: &mut Scan, tm: &mut Tm| parse_into(s, sc, tm, century, year2, pm, have);
        let ok = match d {
            b'a' | b'A' => sc.name(&DAYS).map(|n| tm.wday = n).is_some(),
            b'b' | b'B' | b'h' => sc.name(&MONTHS).map(|n| tm.mon = n).is_some(),
            b'c' => sub("%a %b %e %H:%M:%S %Y", sc, tm),
            b'C' => sc.number(2, false).map(|n| *century = Some(n)).is_some(),
            b'd' | b'e' => sc.range(2, 1, 31).map(|n| tm.mday = n).is_some(),
            b'D' | b'x' => sub("%m/%d/%y", sc, tm),
            b'F' => sub("%Y-%m-%d", sc, tm),
            b'H' | b'k' => sc.range(2, 0, 23).map(|n| tm.hour = n).is_some(),
            b'I' | b'l' => sc.range(2, 1, 12).map(|n| tm.hour = n).is_some(),
            b'j' => sc.range(3, 1, 366).map(|n| tm.yday = n - 1).is_some(),
            b'm' => sc.range(2, 1, 12).map(|n| tm.mon = n - 1).is_some(),
            b'M' => sc.range(2, 0, 59).map(|n| tm.min = n).is_some(),
            b'n' | b't' => {
                sc.spaces();
                true
            }
            b'p' => {
                sc.spaces();
                let rest = &sc.s[sc.at..];
                if rest.len() >= 2 && rest[..2].eq_ignore_ascii_case(b"AM") {
                    *pm = Some(false);
                    sc.at += 2;
                    true
                } else if rest.len() >= 2 && rest[..2].eq_ignore_ascii_case(b"PM") {
                    *pm = Some(true);
                    sc.at += 2;
                    true
                } else {
                    false
                }
            }
            b'r' => sub("%I:%M:%S %p", sc, tm),
            b'R' => sub("%H:%M", sc, tm),
            b's' => match sc.number(20, true) {
                Some(t) => {
                    *tm = local(t);
                    true
                }
                None => false,
            },
            b'S' => sc.range(2, 0, 60).map(|n| tm.sec = n).is_some(),
            b'T' | b'X' => sub("%H:%M:%S", sc, tm),
            b'u' => sc.range(1, 1, 7).map(|n| tm.wday = n % 7).is_some(),
            b'w' => sc.range(1, 0, 6).map(|n| tm.wday = n).is_some(),
            b'U' | b'W' | b'V' => sc.range(2, 0, 53).is_some(),
            b'y' => sc.range(2, 0, 99).map(|n| *year2 = Some(n)).is_some(),
            b'Y' => sc.number(4, true).map(|n| tm.year = n - 1900).is_some(),
            b'z' => {
                sc.spaces();
                let rest = &sc.s[sc.at..];
                if rest.first() == Some(&b'Z') {
                    sc.at += 1;
                    tm.gmtoff = 0;
                    tm.zone = Some("UTC".into());
                    true
                } else if rest.len() >= 5 && (rest[0] == b'+' || rest[0] == b'-') {
                    let digits: String = rest[1..5].iter().map(|&b| b as char).collect();
                    match digits.parse::<i64>() {
                        Ok(n) => {
                            let off = (n / 100) * 3600 + (n % 100) * 60;
                            tm.gmtoff = if rest[0] == b'-' { -off } else { off };
                            // no offset at all is local time, so 0 needs a name
                            tm.zone = if off == 0 { Some("UTC".into()) } else { None };
                            sc.at += 5;
                            true
                        }
                        Err(_) => false,
                    }
                } else {
                    false
                }
            }
            b'Z' => {
                // a zone name: letters
                let start = sc.at;
                while sc.at < sc.s.len() && sc.s[sc.at].is_ascii_alphabetic() {
                    sc.at += 1;
                }
                sc.at > start
            }
            b'%' if sc.s.get(sc.at) == Some(&b'%') => {
                sc.at += 1;
                true
            }
            _ => false,
        };
        if !ok {
            return false;
        }
        match d {
            b'C' | b'y' | b'Y' => have.year = true,
            b'm' | b'b' | b'B' | b'h' => have.month = true,
            b'd' | b'e' => have.mday = true,
            b'j' => have.yday = true,
            b'a' | b'A' | b'u' | b'w' => have.wday = true,
            _ => {}
        }
    }
    true
}

// ---- the natives ----

/// a timestamp argument, as time_t (cut toward zero)
fn timestamp(v: &Value) -> Option<i64> {
    match v {
        Value::Int(_) | Value::Float(_) | Value::Dec(_) | Value::Big(_) => Some(number::to_f64(v).trunc() as i64),
        _ => None,
    }
}

fn now(vm: &mut Vm) -> Result<i64, Flow> {
    Ok(super::io::now(vm)?.trunc() as i64)
}

//. localtime(time): the date and time in the timezone of the computer, as an object with fields like `hour`
//. [time] seconds since 1970, as `time()` gives, default now
//. `month` counts from 0, `year` from 1900, and `wday` (day of the week) from 0, Sunday
//. > t = localtime(); print "$(t.year + 1900)-$(t.month + 1)-$(t.mday)"
fn localtime(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let t = match args.get(0) {
        Some(v) => number::to_f64(v).trunc() as i64,
        None => match now(vm) {
            Ok(t) => t,
            Err(f) => return f,
        },
    };
    local(t).to_value().into()
}

//. gmtime(time): like `localtime`, but in UTC (Greenwich time)
//. > gmtime(0).year == 70
fn gmtime(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let t = match args.get(0) {
        Some(v) => number::to_f64(v).trunc() as i64,
        None => match now(vm) {
            Ok(t) => t,
            Err(f) => return f,
        },
    };
    gm(t).to_value().into()
}

/// time(object): the timestamp of local time fields
pub fn time_of(vm: &mut Vm, v: &Value) -> Flow {
    match v {
        Value::Object(o) => Value::Int(timestamp_of(&Tm::from_object(o))).into(),
        _ => vm.fail("expect a map"),
    }
}

//. strftime(format, time): a date and time as text
//. [format] how to write it: %Y year, %m month, %d day, %H hour, %M minute, %S second; for all see `man strftime`
//. [time] seconds since 1970, or an object from `localtime` or `gmtime`, default now
//. > strftime("%Y-%m-%d %H:%M", localtime())
fn strftime(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Str(fmt)) = args.get(0) else { return vm.fail("strftime requires a format string arg[1]") };
    let fmt = fmt.as_str().to_string();
    let tm = match args.get(1) {
        Some(Value::Object(o)) => Tm::from_object(o),
        Some(v) => match timestamp(v) {
            Some(t) => local(t),
            None => return vm.fail("strftime arg[1] must be a timestamp or a map"),
        },
        None => match now(vm) {
            Ok(t) => local(t),
            Err(f) => return f,
        },
    };
    let mut s = format(&fmt, &tm);
    // the C library writes at most 1023 bytes, nothing when it does not fit
    if s.len() > 1023 {
        s.clear();
    }
    Value::string(s).into()
}

//. strptime(format, text): read a date and time from text, as an object like `localtime` gives; null if it does not fit
//. [format] how it is written, see `strftime`
//. returns how many characters it read as a second result
//. > strptime("%Y-%m-%d", "2014-01-02").mday == 2
fn strptime(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Str(fmt)) = args.get(0) else { return vm.fail("strptime requires a format string arg[1]") };
    let Some(Value::Str(input)) = args.get(1) else { return vm.fail("strptime requires a time string as arg[2]") };
    let Some((tm, took)) = parse(fmt.as_str(), input.as_str()) else { return Value::Null.into() };
    let took = Value::Int(took as i64); // in bytes, as the C library counts
    let as_timestamp = args.named("timestamp").is_some_and(|v| v.truthy());
    let first = if as_timestamp { Value::Int(timestamp_of(&tm)) } else { tm.to_value() };
    Value::Result(gc(vec![first, took])).into()
}
