#ifndef _number_h_
#define _number_h_

#include "tl.h"

tlNum* tlNumTo(tlHandle h);
tlNum* tlNumNeg(tlNum* num);
tlNum* tlNumAdd(tlNum* l, tlNum* r);
tlNum* tlNumSub(tlNum* l, tlNum* r);
tlNum* tlNumMul(tlNum* l, tlNum* r);
tlNum* tlNumDiv(tlNum* l, tlNum* r);
tlNum* tlNumMod(tlNum* l, tlNum* r);
tlNum* tlNumPow(tlNum* l, intptr_t r);
tlHandle tlNumberFloorDiv(tlHandle l, tlHandle r);
tlHandle tlNumberMod(tlHandle l, tlHandle r);
tlHandle tlNumberGcd(tlHandle l, tlHandle r);
tlHandle tlNumberLcm(tlHandle l, tlHandle r);

tlHandle tlNumberAdd(tlTask* task, tlHandle l, tlHandle r, bool sub);
tlHandle tlNumberMul(tlTask* task, tlHandle l, tlHandle r);
tlHandle tlNumberDiv(tlTask* task, tlHandle l, tlHandle r);
tlHandle tlNumberPow(tlTask* task, tlHandle l, tlHandle r);
tlHandle tlNumberSqrt(tlTask* task, tlHandle v);
tlHandle tlNumberNeg(tlHandle v);
tlHandle tlNumberCompare(tlHandle l, tlHandle r);
tlHandle tlNumberFromMath(tlTask* task, tlHandle v, double d);
tlHandle tlNumberRandomDecimal(tlTask* task, tlHandle lo, tlHandle hi, uint64_t (*next)(tlTask*));
tlHandle tlNumberRandomInt(tlTask* task, tlHandle lo, tlHandle hi, bool inclusive, uint64_t (*next)(tlTask*), int* pauseUpto);
tlHandle tlDecimalParse(const char* s, int len);
tlHandle tlDecimalFromDouble(double d);
tlHandle tlDecimalFromDoubleRounded(double d, int digits);
int tlTaskPrecision(tlTask* task);
int tlTaskRounding(tlTask* task);
void tlTaskSetPrecision(tlTask* task, int precision);

int tlFloatFormat(double d, char* buf, int size);
int tlFloatCode(double d, char* buf, int size);
int64_t tlNumberToInt64(tlHandle h);
tlHandle tlNumberFromDouble(double d);

void number_init();

#endif
