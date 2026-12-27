#pragma once
#ifdef __cplusplus
extern "C" {
#endif
typedef unsigned long long jmp_buf[4];
int setjmp(jmp_buf) __attribute__((__returns_twice__));
__attribute__((noreturn)) void longjmp(jmp_buf, int);
#ifdef __cplusplus
}
#endif
