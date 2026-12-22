// icuconv NAME: each stdin line is hex bytes; prints the code points ucnv_toAlgorithmic gives (as XeTeX's input_line)
#include <unicode/ucnv.h>
#include <stdio.h>
#include <string.h>
#include <stdint.h>
int main(int argc, char **argv) {
    UErrorCode e = U_ZERO_ERROR;
    UConverter *c = ucnv_open(argv[1], &e);
    if (U_FAILURE(e)) { printf("open error %d\n", e); return 1; }
    if (argc > 2) { printf("%s\n", ucnv_getName(c, &e)); return 0; }
    static char line[1 << 20]; static char bytes[1 << 19]; static uint32_t out[1 << 19];
    while (fgets(line, sizeof line, stdin)) {
        int n = 0; unsigned v;
        for (char *p = line; sscanf(p, "%2x", &v) == 1; p += 2) bytes[n++] = (char)v;
        e = U_ZERO_ERROR;
        int32_t len = ucnv_toAlgorithmic(UCNV_UTF32_LittleEndian, c, (char *)out, sizeof out, bytes, n, &e);
        if (U_FAILURE(e)) { printf("E%d\n", e); continue; }
        for (int i = 0; i < len / 4; i++) printf(i ? " %X" : "%X", out[i]);
        printf("\n");
    }
    return 0;
}
