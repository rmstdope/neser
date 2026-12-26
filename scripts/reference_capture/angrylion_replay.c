/*
 * Replays a command list NESER's RDP ran through angrylion-rdp-plus's core, the tie-break between
 * NESER and ares (nr-yhds). Built and run by compare_angrylion_n64.py, which fetches angrylion.
 *
 *     angrylion_replay rdram-before.bin commands.bin rdram-after.bin
 *
 * The files are big-endian, as `n64_run --rdp-dump` writes them; angrylion keeps RDRAM as
 * host-order 32-bit words. Each command is fed alone from DMEM (DPC_STATUS XBUS), so RDRAM holds
 * only what the program put there and what the RDP draws.
 */
#include "n64video.h"
#include "msg.h"

#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define DPC_STATUS_XBUS 1u

static uint32_t rdram[RDRAM_MAX_SIZE / 4];
static uint32_t dmem[0x1000 / 4];
static uint32_t dp[DP_NUM_REG];
static uint32_t vi[VI_NUM_REG];
static uint32_t mi_intr;

static void report(const char* format, va_list args)
{
    vfprintf(stderr, format, args);
    fputc('\n', stderr);
}

void msg_error(const char* format, ...)
{
    va_list args;
    va_start(args, format);
    report(format, args);
    exit(1);
}

void msg_warning(const char* format, ...)
{
    va_list args;
    va_start(args, format);
    report(format, args);
    va_end(args);
}

void msg_debug(const char* format, ...)
{
    (void)format;
}

static void no_interrupt(void)
{
}

static FILE* open_file(const char* path, const char* mode)
{
    FILE* file = fopen(path, mode);
    if (!file) {
        perror(path);
        exit(1);
    }
    return file;
}

/* The next big-endian 32-bit word of `file`; 0 at its end. */
static int next_word(FILE* file, uint32_t* word)
{
    uint8_t b[4];
    if (fread(b, 1, 4, file) != 4) {
        return 0;
    }
    *word = (uint32_t)b[0] << 24 | (uint32_t)b[1] << 16 | (uint32_t)b[2] << 8 | b[3];
    return 1;
}

/* A command's length in 64-bit words, from its first word's high half. */
static int command_words(uint32_t high)
{
    uint32_t op = (high >> 24) & 0x3f;
    if (op >= 0x08 && op <= 0x0f) {
        return 4 + (op & 4 ? 8 : 0) + (op & 2 ? 8 : 0) + (op & 1 ? 2 : 0);
    }
    return op == 0x24 || op == 0x25 ? 2 : 1;
}

int main(int argc, char** argv)
{
    if (argc != 4) {
        fprintf(stderr, "usage: %s rdram-before.bin commands.bin rdram-after.bin\n", argv[0]);
        return 1;
    }

    FILE* file = open_file(argv[1], "rb");
    size_t words = 0;
    while (words < RDRAM_MAX_SIZE / 4 && next_word(file, &rdram[words])) {
        words++;
    }
    fclose(file);

    static uint32_t* dp_reg[DP_NUM_REG];
    static uint32_t* vi_reg[VI_NUM_REG];
    for (int i = 0; i < DP_NUM_REG; i++) {
        dp_reg[i] = &dp[i];
    }
    for (int i = 0; i < VI_NUM_REG; i++) {
        vi_reg[i] = &vi[i];
    }

    struct n64video_config config;
    n64video_config_init(&config);
    config.gfx.rdram = (uint8_t*)rdram;
    config.gfx.rdram_size = (uint32_t)(words * 4);
    config.gfx.dmem = (uint8_t*)dmem;
    config.gfx.dp_reg = dp_reg;
    config.gfx.vi_reg = vi_reg;
    config.gfx.mi_intr_reg = &mi_intr;
    config.gfx.mi_intr_cb = no_interrupt;
    config.parallel = false;
    n64video_init(&config);

    file = open_file(argv[2], "rb");
    while (next_word(file, &dmem[0])) {
        int length = command_words(dmem[0]) * 2;
        for (int i = 1; i < length; i++) {
            if (!next_word(file, &dmem[i])) {
                fprintf(stderr, "%s ends inside a command\n", argv[2]);
                return 1;
            }
        }
        dp[DP_START] = dp[DP_CURRENT] = 0;
        dp[DP_END] = (uint32_t)length * 4;
        dp[DP_STATUS] = DPC_STATUS_XBUS;
        n64video_process_list();
    }
    fclose(file);
    n64video_close();

    file = open_file(argv[3], "wb");
    for (size_t i = 0; i < words; i++) {
        uint32_t w = rdram[i];
        uint8_t b[4] = {(uint8_t)(w >> 24), (uint8_t)(w >> 16), (uint8_t)(w >> 8), (uint8_t)w};
        if (fwrite(b, 1, 4, file) != 4) {
            perror(argv[3]);
            return 1;
        }
    }
    return fclose(file) != 0;
}
