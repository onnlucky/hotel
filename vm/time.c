// author: Onne Gorter, license: MIT (see license.txt)

// a time module

#include "platform.h"
#include "time.h"

#include "value.h"
#include "journal.h"
#include "number.h"

static tlSym _s_sec;
static tlSym _s_min;
static tlSym _s_hour;
static tlSym _s_mday;
static tlSym _s_mon;
static tlSym _s_year;
static tlSym _s_wday;
static tlSym _s_yday;
static tlSym _s_isdst;
static tlSym _s_zone;
static tlSym _s_gmtoff;
static tlSym _s_timestamp;

static tlObject* _timeMap;

// TODO add microseconds
static tlHandle object_from_tm(struct tm* tm) {
    tlObject *res = tlClone(_timeMap);
    tlObjectSet_(res, _s_sec, tlINT(tm->tm_sec));
    tlObjectSet_(res, _s_min, tlINT(tm->tm_min));
    tlObjectSet_(res, _s_hour, tlINT(tm->tm_hour));
    tlObjectSet_(res, _s_mon, tlINT(tm->tm_mon));
    tlObjectSet_(res, _s_year, tlINT(tm->tm_year));
    tlObjectSet_(res, _s_wday, tlINT(tm->tm_wday));
    tlObjectSet_(res, _s_mday, tlINT(tm->tm_mday));
    tlObjectSet_(res, _s_yday, tlINT(tm->tm_yday));
    tlObjectSet_(res, _s_isdst, tlINT(tm->tm_isdst));
    tlHandle zone = tm->tm_zone? tlStringFromCopy(tm->tm_zone, 0) : tlNull;
    tlObjectSet_(res, _s_zone, zone);
    tlObjectSet_(res, _s_gmtoff, tlINT(tm->tm_gmtoff));
    return res;
}

static void object_to_tm(tlObject* from, struct tm* tm) {
    tm->tm_sec = tl_int(tlObjectGet(from, _s_sec));
    tm->tm_min = tl_int(tlObjectGet(from, _s_min));
    tm->tm_hour = tl_int(tlObjectGet(from, _s_hour));
    tm->tm_mon = tl_int(tlObjectGet(from, _s_mon));
    tm->tm_year = tl_int(tlObjectGet(from, _s_year));
    tm->tm_wday = tl_int(tlObjectGet(from, _s_wday));
    tm->tm_mday = tl_int(tlObjectGet(from, _s_mday));
    tm->tm_yday = tl_int(tlObjectGet(from, _s_yday));
    tm->tm_isdst = tl_int(tlObjectGet(from, _s_isdst));
    tlString* zone = tlStringCast(tlObjectGet(from, _s_zone));
    tm->tm_zone = zone? (char*)tlStringData(zone) : null;
    tm->tm_gmtoff = tl_int(tlObjectGet(from, _s_gmtoff));
}

// the current time in seconds; an outside effect, so recorded and replayed when the task has a tape
static double now(tlTask* task) {
    tlHandle key = tlSYM("time");
    tlHandle hit = tlTapeGet(task, key);
    if (hit && hit != tlTrue && tlListIs(hit)) return tl_double(tlListGet(tlListAs(hit), 0));
    struct timeval tv;
    gettimeofday(&tv, null);
    double seconds = (double)tv.tv_sec + (double)tv.tv_usec / 1000000.0;
    if (!hit) tlTapePut(task, key, tlListFrom1(tlFLOAT(seconds)));
    return seconds;
}

//. localtime([timestamp]): returns an object which has fields like hour/min/sec representing the timestamp interpreted as the computers local timezone. If no timestamp is given, it uses current time. Also see unix manual "man 3 ctime".
static tlHandle _localtime(tlTask* task, tlArgs* args) {
    time_t time;
    if (tlArgsSize(args) > 0) {
        time = tl_double(tlArgsGet(args, 0));
    } else {
        time = now(task);
    }
    struct tm tm;
    localtime_r(&time, &tm);
    return object_from_tm(&tm);
}

//. gmtime([timestmap]): like #localtime() but interpreting the timestamp as UTC (GMT).
static tlHandle _gmtime(tlTask* task, tlArgs* args) {
    time_t time;
    if (tlArgsSize(args) > 0) {
        time = tl_double(tlArgsGet(args, 0));
    } else {
        time = now(task);
    }
    struct tm tm;
    gmtime_r(&time, &tm);
    return object_from_tm(&tm);
}

//. time([object]): returns a timestamp (a Decimal) from a time object (see #locatime()), if no such object is given, it will return the current time with microsecond precision (as localtime). A timestamp is the number of seconds since 1970. See unix manual "man 2 time".
static tlHandle _time(tlTask* task, tlArgs* args) {
    if (tlArgsSize(args) == 0) return tlDecimalFromDoubleRounded(now(task), 6);

    tlObject* from = tlObjectCast(tlArgsGet(args, 0));
    if (!from) TL_THROW("expect a map");
    struct tm tm;
    object_to_tm(from, &tm);
    return tlNumberFromDouble(mktime(&tm));
}

//. strptime(format, input): returns a time object (see #localtime()) based on a #format string and an #input.
//. See unix manual "man 3 strptime" for exact format.
//. returns a time object and the amount of characters consumed from the input, or #null on any error.
static tlHandle _strptime(tlTask* task, tlArgs* args) {
    tlString* format = tlStringCast(tlArgsGet(args, 0));
    if (!format) TL_THROW("strptime requires a format string arg[1]");
    tlString* input = tlStringCast(tlArgsGet(args, 1));
    if (!input) TL_THROW("strptime requires a time string as arg[2]");

    struct tm tm = {};
    const char* in = tlStringData(input);
    char* out = strptime(in, tlStringData(format), &tm);
    if (!out) return tlNull;

    if (tl_bool(tlArgsGetNamed(args, _s_timestamp))) {
        return tlResultFrom(tlNumberFromDouble(mktime(&tm)), tlINT(out - in), null);
    }
    return tlResultFrom(object_from_tm(&tm), tlINT(out - in), null);
}

//. strftime(format, [timestamp|object]): returns a time string formatted according to #format.
//. It uses the passed in #timestamp or time #object or the current local time. See unix manual "man 3 strftime" for exact format.
//. > strftime("%c", 1406703361) == "Wed Jul 30 08:56:01 2014"
static tlHandle _strftime(tlTask* task, tlArgs* args) {
    tlString* format = tlStringCast(tlArgsGet(args, 0));
    if (!format) TL_THROW("strftime requires a format string arg[1]");

    struct tm tm;
    tlHandle arg1 = tlArgsGet(args, 1);
    if (arg1) {
        if (tlNumberIs(arg1)) {
            time_t time;
            time = tl_double(arg1);
            localtime_r(&time, &tm);
        } else if (tlObjectIs(arg1)) {
            object_to_tm(tlObjectAs(arg1), &tm);
        } else {
            TL_THROW("strftime arg[1] must be a timestamp or a map");
        }
    } else {
        struct timeval tv;
        gettimeofday(&tv, null);
        time_t time = tv.tv_sec;
        localtime_r(&time, &tm);
    }

    char buf[1024];
    int size = strftime(buf, sizeof(buf), tlStringData(format), &tm);
    return tlStringFromCopy(buf, size);
}

void time_init() {
    _s_timestamp = tlSYM("timestamp");

    tlKeySet* keys = tlKeySetNew(11);
    _s_sec = tlSYM("sec"); tlKeySetAdd_(keys, _s_sec);
    _s_min = tlSYM("min"); tlKeySetAdd_(keys, _s_min);
    _s_hour = tlSYM("hour"); tlKeySetAdd_(keys, _s_hour);
    _s_mon = tlSYM("month"); tlKeySetAdd_(keys, _s_mon);
    _s_year = tlSYM("year"); tlKeySetAdd_(keys, _s_year);
    _s_wday = tlSYM("wday"); tlKeySetAdd_(keys, _s_wday);
    _s_mday = tlSYM("mday"); tlKeySetAdd_(keys, _s_mday);
    _s_yday = tlSYM("yday"); tlKeySetAdd_(keys, _s_yday);
    _s_isdst = tlSYM("isdst"); tlKeySetAdd_(keys, _s_isdst);
    _s_zone = tlSYM("zone"); tlKeySetAdd_(keys, _s_zone);
    _s_gmtoff = tlSYM("gmtoff"); tlKeySetAdd_(keys, _s_gmtoff);
    _timeMap = tlObjectNew(keys);

    tl_register_global("time", tlNATIVE(_time, "time"));
    tl_register_global("localtime", tlNATIVE(_localtime, "localtime"));
    tl_register_global("gmtime", tlNATIVE(_gmtime, "gmtime"));
    tl_register_global("strptime", tlNATIVE(_strptime, "strptime"));
    tl_register_global("strftime", tlNATIVE(_strftime, "strftime"));
}

