/* Stands in for Chrome's library in tests. It reads one line, whose place and text tell what it was given. */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

struct bitmap {
    void *owner;
    const uint8_t *pixels;
    size_t row_bytes;
    void *colour_space;
    int32_t colour_type, alpha_type, width, height;
    uint8_t flags;
};

/* Chrome's own library names functions like this one, which the program has to have. */
void *unsupported_gzopen(const char *path, const char *mode);

static uint32_t (*size_of)(const char *);
static void (*content_of)(const char *, uint32_t, void *);
static char word[64];

void SetFileContentFunctions(uint32_t (*size)(const char *), void (*content)(const char *, uint32_t, void *)) {
    size_of = size;
    content_of = content;
}

_Bool InitOCRUsingCallback(void) {
    uint32_t size = size_of("models/word.txt");
    printf("a library may talk\n");
    fflush(stdout);
    if (size == 0 || size >= sizeof word || size_of("models/none.txt") != 0 || unsupported_gzopen("", "")) return 0;
    content_of("models/word.txt", size, word);
    return 1;
}

uint32_t GetMaxImageDimension(void) { return 2048; }

uint8_t *PerformOCR(const struct bitmap *b, uint32_t *length) {
    if (!b->owner || b->colour_type != 6 || b->alpha_type != 2 || b->row_bytes != 4u * b->width) return NULL;
    uint8_t first = b->pixels[0], last = b->pixels[b->row_bytes * b->height - 4];
    if (first == 13) abort();
    if (first == 14) return NULL;
    /* lines: { place: { x: first, y: last, width, height }, text } with numbers under 128 */
    uint8_t *out = malloc(128);
    uint8_t place[] = {8, first, 16, last, 24, (uint8_t)b->width, 32, (uint8_t)b->height};
    uint8_t text = strlen(word);
    uint8_t *p = out;
    *p++ = 18, *p++ = 2 + sizeof place + 2 + text;
    *p++ = 18, *p++ = sizeof place;
    memcpy(p, place, sizeof place), p += sizeof place;
    *p++ = 26, *p++ = text;
    memcpy(p, word, text), p += text;
    *length = p - out;
    return out;
}

void FreeLibraryAllocatedCharArray(uint8_t *memory) { free(memory); }
