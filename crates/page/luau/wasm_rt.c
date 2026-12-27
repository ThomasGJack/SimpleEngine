// Ce que Luau attend de la bibliothèque C et que celle du navigateur (wasi-libc) n'a pas :
// les sauts d'une erreur de script, posés sur les exceptions WebAssembly, et `clock`.
//
// Deux jeux de noms : `saveSetjmp` / `testSetjmp` pour LLVM 18, `__wasm_setjmp` pour les suivants.

#include <setjmp.h>
#include <time.h>

typedef unsigned long word;

void *malloc(word);
void *realloc(void *, word);

struct jump {
    void *env;
    int value;
};

struct place {
    void *id;
    unsigned label;
    struct jump jump;
};

void __wasm_setjmp(void *env, unsigned label, void *id) {
    struct place *place = env;
    place->id = id;
    place->label = label;
}

unsigned __wasm_setjmp_test(void *env, void *id) {
    struct place *place = env;
    return place->id == id ? place->label : 0;
}

void __wasm_longjmp(void *env, int value) {
    struct place *place = env;
    place->jump.env = env;
    place->jump.value = value ? value : 1;
    __builtin_wasm_throw(1, &place->jump);
}

struct entry {
    word id;
    unsigned label;
};

static unsigned second_result;
static word last_id;

unsigned getTempRet0(void) { return second_result; }

struct entry *saveSetjmp(word *env, unsigned label, struct entry *table, unsigned size) {
    unsigned i = 0;
    *env = ++last_id;
    while (i < size && table[i].id) i++;
    if (i >= size) {
        size *= 2;
        table = realloc(table, sizeof(*table) * (size + 1));
        if (!table) __builtin_trap();
    }
    table[i].id = *env;
    table[i].label = label;
    table[i + 1].id = 0;
    second_result = size;
    return table;
}

unsigned testSetjmp(word id, struct entry *table, unsigned size) {
    for (unsigned i = 0; i < size && table[i].id; i++)
        if (table[i].id == id) return table[i].label;
    return 0;
}

// Le compilateur de Luau ne lance d'exception C++ que s'il manque de mémoire ou rencontre un
// script démesuré : la page s'arrête alors avec un message, au lieu de continuer de travers.
void *__cxa_allocate_exception(word size) { return malloc(size); }
__attribute__((noreturn)) void __cxa_throw(void *object, void *type, void *destructor) {
    (void)object, (void)type, (void)destructor;
    __builtin_trap();
}

clock_t clock(void) {
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    return now.tv_sec * 1000000ll + now.tv_nsec / 1000;
}
