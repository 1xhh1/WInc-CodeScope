#include "../include/limits_demo.h"

int check(int t) {
#if defined(BOARD) && BOARD == 2
    return STATUS(t + 1);
#else
    return 0;
#endif
}

int JOIN(read_, input)(void) { return 1; }
const char *tag = LABEL(input);
