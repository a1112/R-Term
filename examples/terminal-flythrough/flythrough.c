#define _POSIX_C_SOURCE 200809L
#define _DARWIN_C_SOURCE

#include "scenes.h"

#include <errno.h>
#include <inttypes.h>
#include <math.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>
#ifdef __APPLE__
#include <mach/mach_time.h>
#endif

#define SYNC_ON "\033[?2026h"
#define SYNC_OFF "\033[?2026l"

typedef struct {
    Scene scene;
    uint32_t seed;
    int fps, columns, rows, frames;
    int delta, palette, headless, sync;
    const char *metrics;
} Options;

typedef struct {
    uint32_t upper, lower;
} Cell;

typedef struct {
    unsigned char *data;
    size_t length;
} Buffer;

typedef struct {
    Canvas canvas;
    Cell *previous, *current;
    Buffer ansi;
    int fresh;
} Screen;

static volatile sig_atomic_t interrupted;
static volatile sig_atomic_t resized;

static void on_signal(int number) {
    if (number == SIGWINCH)
        resized = 1;
    else
        interrupted = number;
}

static double monotonic(void) {
#ifdef __APPLE__
    static mach_timebase_info_data_t timebase;
    if (!timebase.denom)
        mach_timebase_info(&timebase);
    return (double)mach_absolute_time() * timebase.numer / timebase.denom / 1e9;
#else
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return ts.tv_sec + ts.tv_nsec / 1e9;
#endif
}

static void wait_until(double deadline) {
    double delay;
    while (!interrupted && !resized && (delay = deadline - monotonic()) > 0) {
        struct timespec remaining = {(time_t)delay, (long)(fmod(delay, 1) * 1e9)};
        nanosleep(&remaining, NULL);
    }
}

static void append(Buffer *buffer, const char *text) {
    size_t size = strlen(text);
    memcpy(buffer->data + buffer->length, text, size);
    buffer->length += size;
}

static void byte(Buffer *buffer, unsigned char value) {
    buffer->data[buffer->length++] = value;
}

static void number(Buffer *buffer, unsigned value) {
    unsigned char digits[10];
    size_t count = 0;
    do {
        digits[count++] = (unsigned char)('0' + value % 10);
        value /= 10;
    } while (value);
    while (count)
        byte(buffer, digits[--count]);
}

static void cup(Buffer *buffer, int row, int column) {
    append(buffer, "\033[");
    number(buffer, (unsigned)row);
    byte(buffer, ';');
    number(buffer, (unsigned)column);
    byte(buffer, 'H');
}

static uint32_t palette_color(uint32_t rgb) {
    int r = (rgb >> 16) & 255, g = (rgb >> 8) & 255, b = rgb & 255;
    int min = r < g ? r : g;
    int max = r > g ? r : g;
    min = min < b ? min : b;
    max = max > b ? max : b;
    if (max - min < 17) {
        int level = (min + max) / 2;
        return level < 8 ? 16 : level >= 243 ? 231 : (uint32_t)(232 + (level - 8) / 10);
    }
    int red = r < 48 ? 0 : r < 115 ? 1 : (r - 35) / 40;
    int green = g < 48 ? 0 : g < 115 ? 1 : (g - 35) / 40;
    int blue = b < 48 ? 0 : b < 115 ? 1 : (b - 35) / 40;
    return (uint32_t)(16 + 36 * red + 6 * green + blue);
}

static void color(Buffer *buffer, uint32_t value, int background, int palette) {
    append(buffer, background ? "\033[48;" : "\033[38;");
    if (palette) {
        append(buffer, "5;");
        number(buffer, value);
    } else {
        append(buffer, "2;");
        number(buffer, (value >> 16) & 255);
        byte(buffer, ';');
        number(buffer, (value >> 8) & 255);
        byte(buffer, ';');
        number(buffer, value & 255);
    }
    byte(buffer, 'm');
}

static int different(Cell first, Cell second) {
    return first.upper != second.upper || first.lower != second.lower;
}

static void paint_cells(Screen *screen, Options options) {
    int width = screen->canvas.width;
    int height = screen->canvas.height / 2;
    const uint32_t *pixels = screen->canvas.pixels;
    for (int y = 0; y < height; y++) {
        for (int x = 0; x < width; x++) {
            uint32_t upper = pixels[(size_t)(2 * y) * width + x];
            uint32_t lower = pixels[(size_t)(2 * y + 1) * width + x];
            if (options.palette) {
                upper = palette_color(upper);
                lower = palette_color(lower);
            } else {
                upper &= UINT32_C(0xfcfcfc);
                lower &= UINT32_C(0xfcfcfc);
            }
            screen->current[(size_t)y * width + x] = (Cell){upper, lower};
        }
    }
}

static size_t encode(Screen *screen, Options options) {
    Buffer *buffer = &screen->ansi;
    buffer->length = 0;
    int width = screen->canvas.width, height = screen->canvas.height / 2;
    uint32_t foreground = UINT32_MAX, background = UINT32_MAX;
    if (options.sync)
        append(buffer, SYNC_ON);
    if (screen->fresh) {
        append(buffer, "\033[2J\033[1;1H\033[1mR-TERM FLYTHROUGH  /  ");
        append(buffer, options.scene == STATION ? "ORBITAL STATION" : "NIGHT CIRCUIT");
        append(buffer, "\033[0m");
        cup(buffer, height + 2, 1);
        append(buffer, "Left/Right Camera   R Center   Q Quit");
    }
    for (int y = 0; y < height; y++) {
        int preceding = -2;
        for (int x = 0; x < width; x++) {
            size_t index = (size_t)y * width + x;
            Cell cell = screen->current[index];
            if (!screen->fresh && options.delta && !different(cell, screen->previous[index]))
                continue;
            if (x != preceding + 1)
                cup(buffer, y + 2, x + 1);
            if (cell.lower != background) {
                color(buffer, cell.lower, 1, options.palette);
                background = cell.lower;
            }
            if (cell.upper == cell.lower) {
                byte(buffer, ' ');
            } else {
                if (cell.upper != foreground) {
                    color(buffer, cell.upper, 0, options.palette);
                    foreground = cell.upper;
                }
                append(buffer, "▀");
            }
            preceding = x;
        }
    }
    size_t before_end = buffer->length;
    if (before_end == (options.sync ? sizeof(SYNC_ON) - 1 : 0))
        return buffer->length = 0;
    append(buffer, "\033[0m");
    if (options.sync)
        append(buffer, SYNC_OFF);
    Cell *saved = screen->previous;
    screen->previous = screen->current;
    screen->current = saved;
    screen->fresh = 0;
    return buffer->length;
}

static int write_bytes(const void *data, size_t length, int cleanup) {
    const unsigned char *pending = data;
    while (length && (cleanup || !interrupted)) {
        ssize_t written = write(STDOUT_FILENO, pending, length);
        if (written < 0 && errno == EINTR)
            continue;
        if (written <= 0)
            return -1;
        pending += written;
        length -= (size_t)written;
    }
    return length ? -1 : 0;
}

static void free_screen(Screen *screen) {
    free(screen->canvas.pixels);
    free(screen->canvas.depth);
    free(screen->previous);
    free(screen->current);
    free(screen->ansi.data);
    *screen = (Screen){0};
}

static int reset_screen(Screen *screen, int columns, int rows) {
    free_screen(screen);
    if (columns < 60 || rows < 20 || columns > 400 || rows > 160)
        return 0;
    size_t cells = (size_t)(columns - 1) * (rows - 2);
    screen->canvas = (Canvas){columns - 1, 2 * (rows - 2),
                              malloc(2 * cells * sizeof(uint32_t)),
                              malloc((size_t)columns * sizeof(double))};
    screen->previous = malloc(cells * sizeof(Cell));
    screen->current = malloc(cells * sizeof(Cell));
    /* One CUP, two RGB SGRs and a UTF-8 half block use at most 52 bytes per cell. */
    screen->ansi.data = malloc(cells * 56 + 512);
    screen->fresh = 1;
    return screen->canvas.pixels && screen->canvas.depth && screen->previous &&
           screen->current && screen->ansi.data ? 1 : -1;
}

static int check_input(double *steer, int *escape_state) {
    unsigned char data[128];
    ssize_t count = read(STDIN_FILENO, data, sizeof(data));
    for (ssize_t i = 0; i < count; i++) {
        unsigned char key = data[i];
        if (key == 'q' || key == 'Q' || key == 3)
            return 0;
        if (*escape_state == 2 && (key == 'D' || key == 'C')) {
            *steer = fmax(-1.1, fmin(1.1, *steer + (key == 'D' ? -.1 : .1)));
        } else if (key == 'a' || key == 'd') {
            *steer = fmax(-1.1, fmin(1.1, *steer + (key == 'a' ? -.1 : .1)));
        } else if (key == 'r' || key == 'R') {
            *steer = 0;
        }
        *escape_state = key == 27 ? 1 : *escape_state == 1 && (key == '[' || key == 'O') ? 2 : 0;
    }
    return 1;
}

static int terminal_start(struct termios *saved) {
    if (!isatty(STDOUT_FILENO) || tcgetattr(STDIN_FILENO, saved) != 0)
        return 0;
    struct termios raw = *saved;
    raw.c_iflag &= ~(ICRNL | IXON);
    raw.c_lflag &= ~(ECHO | ICANON | ISIG | IEXTEN);
    raw.c_cc[VMIN] = 0;
    raw.c_cc[VTIME] = 0;
    return tcsetattr(STDIN_FILENO, TCSANOW, &raw) == 0;
}

static const char USAGE[] =
    "Usage: flythrough [--scene station|circuit] [--fps 1..240] [--seed N]\n"
    "                  [--redraw full|delta] [--color truecolor|256] [--no-sync]\n"
    "                  [--frames N] [--metrics NEW_JSONL]\n"
    "                  [--headless [--cols 60..400] [--rows 20..160]]\n";

static int parse_number(const char *value, uint32_t min, uint32_t max, uint32_t *out) {
    char *end;
    if (*value < '0' || *value > '9')
        return 0;
    errno = 0;
    unsigned long count = strtoul(value, &end, 10);
    if (errno || *end || count < min || count > max)
        return 0;
    *out = (uint32_t)count;
    return 1;
}

static int parse(Options *options, int argc, char **argv) {
    for (int arg = 1; arg < argc; arg++) {
        const char *key = argv[arg];
        if (!strcmp(key, "--headless")) {
            options->headless = 1;
            continue;
        }
        if (!strcmp(key, "--no-sync")) {
            options->sync = 0;
            continue;
        }
        if (++arg == argc)
            return 0;
        const char *value = argv[arg];
        uint32_t n;
        if (!strcmp(key, "--metrics"))
            options->metrics = value;
        else if (!strcmp(key, "--scene") && (!strcmp(value, "station") || !strcmp(value, "circuit")))
            options->scene = !strcmp(value, "circuit") ? CIRCUIT : STATION;
        else if (!strcmp(key, "--redraw") && (!strcmp(value, "delta") || !strcmp(value, "full")))
            options->delta = !strcmp(value, "delta");
        else if (!strcmp(key, "--color") && (!strcmp(value, "256") || !strcmp(value, "truecolor")))
            options->palette = !strcmp(value, "256");
        else if (!strcmp(key, "--fps") && parse_number(value, 1, 240, &n))
            options->fps = (int)n;
        else if (!strcmp(key, "--cols") && parse_number(value, 60, 400, &n))
            options->columns = (int)n;
        else if (!strcmp(key, "--rows") && parse_number(value, 20, 160, &n))
            options->rows = (int)n;
        else if (!strcmp(key, "--frames") && parse_number(value, 1, 1000000, &n))
            options->frames = (int)n;
        else if (!strcmp(key, "--seed") && parse_number(value, 0, UINT32_MAX, &n))
            options->seed = n;
        else
            return 0;
    }
    return options->headless || (!options->columns && !options->rows);
}

static void record(FILE *file, uint64_t slot, size_t length, double generated, double encoded,
                   double started, double finished) {
    if (file)
        fprintf(file, "{\"slot\":%" PRIu64 ",\"bytes\":%zu,\"started\":%.9f,\"finished\":%.9f,"
                      "\"render_ms\":%.6f,\"encode_ms\":%.6f}\n",
                slot, length, started, finished, generated * 1000, encoded * 1000);
}

int main(int argc, char **argv) {
    Options options = { .scene = STATION, .seed = 42, .fps = 120, .delta = 1, .sync = 1 };
    if (argc == 2 && (!strcmp(argv[1], "--help") || !strcmp(argv[1], "-h"))) {
        fputs(USAGE, stdout);
        return 0;
    }
    if (!parse(&options, argc, argv)) {
        fputs(USAGE, stderr);
        return 2;
    }
    if (options.headless && !options.frames)
        options.frames = 240;
    FILE *metrics = options.metrics ? fopen(options.metrics, "wx") : NULL;
    if (options.metrics && !metrics) {
        perror(options.metrics);
        return 1;
    }
    struct sigaction action = { .sa_handler = on_signal };
    sigemptyset(&action.sa_mask);
    sigaction(SIGTERM, &action, NULL);
    sigaction(SIGINT, &action, NULL);
    sigaction(SIGHUP, &action, NULL);
    sigaction(SIGWINCH, &action, NULL);
    struct termios saved;
    if (!options.headless && !terminal_start(&saved)) {
        fputs("Flythrough requires an interactive POSIX terminal. Use --headless for source timing.\n", stderr);
        if (metrics)
            fclose(metrics);
        return 1;
    }

    static const char enter[] = "\033[?1049h\033[?25l\033[?7l";
    static const char leave[] = SYNC_OFF "\033[0m\033[?7h\033[?25h\033[?1049l";
    int status = !options.headless && write_bytes(enter, sizeof(enter) - 1, 0) < 0;
    Screen screen = {0};
    int count = 0, size_state = 0, escape_state = 0;
    uint64_t slot = 0, total = 0, checksum = UINT64_C(14695981039346656037);
    double steer = 0, epoch = monotonic(), wall_start = epoch;
    resized = 1;
    while (!status && !interrupted && (!options.frames || count < options.frames)) {
        if (resized) {
            resized = 0;
            struct winsize size = {0};
            if (!options.headless)
                ioctl(STDOUT_FILENO, TIOCGWINSZ, &size);
            int columns = options.headless ? (options.columns ? options.columns : 120) : size.ws_col;
            int rows = options.headless ? (options.rows ? options.rows : 36) : size.ws_row;
            size_state = reset_screen(&screen, columns, rows);
            if (size_state <= 0) {
                if (size_state < 0 || options.headless) {
                    status = 1;
                    break;
                }
                static const char resize_notice[] = "\033[2J\033[HUse 60x20 through 400x160 (Q Quit)";
                write_bytes(resize_notice, sizeof(resize_notice) - 1, 0);
            }
        }
        if (!options.headless) {
            if (!check_input(&steer, &escape_state))
                break;
            if (!size_state) {
                wait_until(monotonic() + .05);
                continue;
            }
            wait_until(epoch + (double)slot / options.fps);
            if (interrupted || resized)
                continue;
        }
        double start = monotonic();
        if (!options.headless) {
            uint64_t now_slot = (uint64_t)((start - epoch) * options.fps);
            if (now_slot > slot)
                slot = now_slot;
        }
        draw_scene(screen.canvas, options.scene, options.seed, fmod((double)slot / options.fps, 3600), steer);
        double generated = monotonic();
        paint_cells(&screen, options);
        size_t length = encode(&screen, options);
        double started = monotonic();
        if (options.headless) {
            for (size_t i = 0; i < length; i++)
                checksum = (checksum ^ screen.ansi.data[i]) * UINT64_C(1099511628211);
        } else if (length && write_bytes(screen.ansi.data, length, 0) < 0) {
            status = !interrupted;
            break;
        }
        double finished = monotonic();
        record(metrics, slot, length, generated - start, started - generated, started, finished);
        total += length;
        count++;
        slot++;
        if (!options.headless) {
            uint64_t next = (uint64_t)((finished - epoch) * options.fps) + 1;
            if (next > slot)
                slot = next;
        }
    }
    if (metrics && fclose(metrics))
        status = 1;
    if (!options.headless) {
        tcsetattr(STDIN_FILENO, TCSANOW, &saved);
        write_bytes(leave, sizeof(leave) - 1, 1);
    } else if (!status) {
        printf("{\"frames\":%d,\"bytes\":%" PRIu64 ",\"checksum\":\"%016" PRIx64
               "\",\"seconds\":%.9f}\n",
               count, total, checksum, monotonic() - wall_start);
    }
    free_screen(&screen);
    return status;
}
