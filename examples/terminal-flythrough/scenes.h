#ifndef RTERM_FLYTHROUGH_SCENES_H
#define RTERM_FLYTHROUGH_SCENES_H

#include <stdint.h>

typedef enum { STATION, CIRCUIT } Scene;

typedef struct {
    int width, height;
    uint32_t *pixels;
    double *depth;
} Canvas;

void draw_scene(Canvas canvas, Scene scene, uint32_t seed, double time, double steer);

#endif
