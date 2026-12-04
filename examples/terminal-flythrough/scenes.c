#include "scenes.h"

#include <math.h>
#include <stdlib.h>

#define TURN 6.283185307179586
#define STATION_SIZE 25

typedef struct { double forward, side; unsigned style; } Sprite;

static double clamp(double value, double low, double high) {
    return fmin(fmax(value, low), high);
}

static uint32_t rgb(int r, int g, int b) {
    return (uint32_t)r << 16 | (uint32_t)g << 8 | (uint32_t)b;
}

static uint32_t blend(uint32_t from, uint32_t to, double factor) {
    int weight = (int)(256 * clamp(factor, 0, 1));
    int r = (((from >> 16) & 255) * (256 - weight) + ((to >> 16) & 255) * weight) >> 8;
    int g = (((from >> 8) & 255) * (256 - weight) + ((to >> 8) & 255) * weight) >> 8;
    int b = ((from & 255) * (256 - weight) + (to & 255) * weight) >> 8;
    return rgb(r, g, b);
}

static uint32_t hash(uint32_t value) {
    value ^= value >> 16;
    value *= UINT32_C(0x7feb352d);
    value ^= value >> 15;
    value *= UINT32_C(0x846ca68b);
    return value ^ (value >> 16);
}

static double fract(double value) {
    return value - floor(value);
}

static void put(Canvas c, int x, int y, uint32_t color) {
    c.pixels[(size_t)y * c.width + x] = color;
}

static int sprite_order(const void *first, const void *second) {
    double a = ((const Sprite *)first)->forward, b = ((const Sprite *)second)->forward;
    return (a < b) - (a > b);
}

static int wall_at(int x, int y) {
    if (x <= 0 || y <= 0 || x >= STATION_SIZE - 1 || y >= STATION_SIZE - 1)
        return 1 + ((x + y) & 1);
    if ((x == 10 || x == 14) && (y == 10 || y == 14))
        return 3;
    if ((x == 4 || x == 20) && (y % 9 >= 2 && y % 9 <= 6))
        return 2;
    if ((y == 4 || y == 20) && (x % 9 >= 2 && x % 9 <= 6))
        return 1;
    return 0;
}

static void station_floor(Canvas c, double cx, double cy, double dx, double dy,
                          double horizon, double focal_y, double pulse) {
    const uint32_t fog = 0x101728;
    for (int y = 0; y < c.height; y++) {
        double elevation = y + .5 - horizon;
        int floor_side = elevation > 0;
        double distance = fmin(35, focal_y * .94 / fmax(.5, fabs(elevation)));
        double wx = cx + distance * (dx + dy * .72);
        double wy = cy + distance * (dy - dx * .72);
        double step_x = -dy * 1.44 * distance / c.width;
        double step_y = dx * 1.44 * distance / c.width;
        double fade = fmin(.96, distance * .045);
        for (int x = 0; x < c.width; x++, wx += step_x, wy += step_y) {
            double tile_x = floor(wx), tile_y = floor(wy);
            double tx = wx - tile_x, ty = wy - tile_y;
            int alternate = ((int)tile_x ^ (int)tile_y) & 1;
            uint32_t base = floor_side ? (alternate ? 0x36455b : 0x29374c)
                                       : (alternate ? 0x303448 : 0x242b3c);
            if (tx < .04 || ty < .04) {
                base = 0x151e30;
            } else if (floor_side && tx > .88 && ty > .15 && ty < .85 && ((int)tile_x % 4 == 0)) {
                base = blend(0x1595b5, 0x74e9e1, pulse);
            } else if (!floor_side && alternate && tx > .25 && tx < .75 && ty > .4 && ty < .6) {
                base = 0xd99855;
            }
            put(c, x, y, blend(base, fog, fade));
        }
    }
}

static void station_walls(Canvas c, double cx, double cy, double dx, double dy,
                          double horizon, double focal_y, double pulse) {
    static const uint32_t wall_colors[] = {0, 0x447c9c, 0x98836c, 0x6b7590};
    for (int x = 0; x < c.width; x++) {
        double camera_x = 1.44 * ((x + .5) / c.width - .5);
        double rx = dx - dy * camera_x, ry = dy + dx * camera_x;
        double delta_x = rx == 0 ? 1e30 : fabs(1 / rx);
        double delta_y = ry == 0 ? 1e30 : fabs(1 / ry);
        int mx = (int)cx, my = (int)cy;
        int sx = rx < 0 ? -1 : 1, sy = ry < 0 ? -1 : 1;
        double side_x = (rx < 0 ? cx - mx : mx + 1 - cx) * delta_x;
        double side_y = (ry < 0 ? cy - my : my + 1 - cy) * delta_y;
        double distance;
        int side, material;
        do {
            side = side_x > side_y;
            if (side) {
                my += sy;
                distance = side_y;
                side_y += delta_y;
            } else {
                mx += sx;
                distance = side_x;
                side_x += delta_x;
            }
            material = wall_at(mx, my);
        } while (!material);
        c.depth[x] = distance;
        double height = 1.88 * focal_y / fmax(.08, distance);
        double top = horizon - height / 2, u = fract(side ? cx + rx * distance : cy + ry * distance);
        int first = (int)fmax(0, top), last = (int)fmin(c.height, ceil(top + height));
        double fog = clamp(distance * .047 + side * .16, 0, .92);
        for (int y = first; y < last; y++) {
            double v = (y + .5 - top) / height;
            uint32_t color = wall_colors[material];
            if (u < .06 || u > .94 || v < .09 || v > .91)
                color = 0x253147;
            else if (material == 3 && v > .23 && v < .30)
                color = blend(0x1c9bb1, 0xa4f5f1, pulse);
            else if (material == 2 && v > .64 && v < .74)
                color = ((int)(u * 15) & 1) ? 0xf7b757 : 0x242638;
            else if (fract(v * 7) < .09 || fract(u * 4 + floor(v * 7) * .5) < .10)
                color = blend(color, 0x202736, .45);
            put(c, x, y, blend(color, 0x11192d, fog));
        }
    }
}

static void station_drones(Canvas c, uint32_t seed, double time, double cx, double cy,
                           double dx, double dy, double horizon, double focal_y) {
    Sprite drones[18];
    for (unsigned i = 0; i < sizeof(drones) / sizeof(*drones); i++) {
        uint32_t style = hash(seed + i);
        double angle = i * TURN / 18 + time * (.20 + (style & 7) * .011);
        double radius = 4.0 + (style % 10) * .44;
        double x = 12.5 + radius * cos(angle) - cx, y = 12.5 + radius * sin(angle) - cy;
        drones[i] = (Sprite){x * dx + y * dy, -x * dy + y * dx, style};
    }
    qsort(drones, sizeof(drones) / sizeof(*drones), sizeof(*drones), sprite_order);
    for (unsigned i = 0; i < sizeof(drones) / sizeof(*drones); i++) {
        Sprite s = drones[i];
        if (s.forward < .45)
            continue;
        double center_x = c.width * (.5 + s.side / (1.44 * s.forward));
        double center_y = horizon - (0.08 + 0.13 * sin(time * 3 + (s.style % 151))) * focal_y / s.forward;
        double rw = .46 * c.width / (1.44 * s.forward), rh = .29 * focal_y / s.forward;
        int left = (int)clamp(floor(center_x - rw), 0, c.width);
        int right = (int)clamp(ceil(center_x + rw), 0, c.width);
        int top = (int)clamp(floor(center_y - rh), 0, c.height);
        int bottom = (int)clamp(ceil(center_y + rh), 0, c.height);
        uint32_t signal = (s.style & 1) ? 0x72ffdc : 0xffb34e;
        for (int x = left; x < right; x++) {
            if (s.forward >= c.depth[x])
                continue;
            double u = (x + .5 - center_x) / rw;
            for (int y = top; y < bottom; y++) {
                double v = (y + .5 - center_y) / rh;
                if (u * u + v * v > 1)
                    continue;
                uint32_t body = fabs(v) < .23 && (fabs(u) < .3 || fabs(u) > .66)
                              ? signal : v < 0 ? 0x66829c : 0x304259;
                put(c, x, y, blend(body, 0x142034, s.forward * .045));
            }
        }
    }
}

static void station(Canvas c, uint32_t seed, double time, double steer) {
    double orbit = time * .37 + (seed % 97) * .036;
    double cx = 12.5 + 5.35 * cos(orbit), cy = 12.5 + 5.35 * sin(orbit);
    double angle = orbit + TURN / 4 + .74 * sin(time * .63) + steer;
    double dx = cos(angle), dy = sin(angle);
    double horizon = c.height * .49 + sin(time * 2.6) * 1.35;
    double focal_y = c.width * .59;
    double pulse = .5 + .5 * sin(time * 5.7);
    station_floor(c, cx, cy, dx, dy, horizon, focal_y, pulse);
    station_walls(c, cx, cy, dx, dy, horizon, focal_y, pulse);
    station_drones(c, seed, time, cx, cy, dx, dy, horizon, focal_y);
}

static double road_center(Canvas c, double distance, double bend, double bend2, double steer) {
    return c.width * (.5 + bend * distance / (distance + 14)
                      + bend2 * distance / (distance + 64) - steer * .12);
}

static double road_width(Canvas c, double distance) {
    return c.width * 8.8 / (distance + 10);
}

static void skyline(Canvas c, uint32_t seed, double horizon, double time, double bend) {
    const uint32_t sky_top = 0x0d1335, sky_bottom = 0x9a4b73;
    for (int x = 0; x < c.width; x++) {
        double world = x + 11 * time + c.width * bend;
        int tower = (int)floor(world / 6);
        unsigned far = hash(seed + (uint32_t)tower * 1433);
        world = x + 19 * time + c.width * bend * 1.5;
        int near_tower = (int)floor(world / 10);
        unsigned near = hash(seed + (uint32_t)near_tower * 1709);
        double far_top = horizon - c.height * (.06 + (far & 31) * .0045);
        double near_top = horizon - c.height * (.035 + (near & 31) * .006);
        int lane = (int)(world - near_tower * 10.0);
        for (int y = 0; y < (int)ceil(horizon); y++) {
            uint32_t color = blend(sky_top, sky_bottom, y / horizon);
            unsigned star = hash(seed + (uint32_t)(x + y * c.width));
            if (y < horizon * .56 && star % 167 == 0)
                color = 0xb7c5e9;
            if (y >= far_top)
                color = 0x372b53;
            if (y >= near_top && lane < 8 && (near & 3) != 0) {
                color = 0x1b1e3a;
                if (lane % 3 == 1 && y % 4 == 1 && hash(near + (uint32_t)(y * 13 + lane)) % 3)
                    color = (near & 4) ? 0xe19867 : 0x5196ca;
            }
            put(c, x, y, color);
        }
    }
}

static void traffic(Canvas c, uint32_t seed, double time, double horizon, double rise,
                    double bend, double bend2, double steer) {
    Sprite cars[14];
    for (unsigned i = 0; i < sizeof(cars) / sizeof(*cars); i++) {
        unsigned style = hash(seed + i * 573);
        double travel = time * (4.5 + (style % 7) * .33);
        double distance = 4.0 + 125 * fract(i * .183 + 9.0 - travel / 125);
        double lane = ((int)(style % 3) - 1) * .62 + .09 * sin(time + i);
        cars[i] = (Sprite){distance, lane, style};
    }
    qsort(cars, sizeof(cars) / sizeof(*cars), sizeof(*cars), sprite_order);
    for (unsigned i = 0; i < sizeof(cars) / sizeof(*cars); i++) {
        Sprite s = cars[i];
        double width = road_width(c, s.forward);
        double center_x = road_center(c, s.forward, bend, bend2, steer) + s.side * width;
        double floor_y = horizon + rise / s.forward, rw = width * .20, rh = rw * .57;
        int top = (int)clamp(floor(floor_y - rh), 0, c.height);
        int bottom = (int)clamp(ceil(floor_y), 0, c.height);
        int left = (int)clamp(floor(center_x - rw), 0, c.width);
        int right = (int)clamp(ceil(center_x + rw), 0, c.width);
        for (int y = top; y < bottom; y++) {
            double v = (floor_y - y - .5) / rh;
            for (int x = left; x < right; x++) {
                double u = fabs(x + .5 - center_x) / rw;
                if (u > (v < .55 ? 1.0 : .65))
                    continue;
                uint32_t color = (s.style & 1) ? 0x279790 : 0x8967c4;
                if (v > .52)
                    color = 0x46627d;
                else if (v > .18 && v < .46 && u > .57)
                    color = 0xff4a5c;
                else if (v < .13)
                    color = 0x261c35;
                put(c, x, y, blend(color, 0x302c47, s.forward * .006));
            }
        }
    }
}

static void circuit(Canvas c, uint32_t seed, double time, double steer) {
    double bend = .61 * sin(time * .57), bend2 = .33 * sin(time * .29 + 1);
    double horizon = c.height * (.40 + .045 * sin(time * .81));
    double rise = c.height * 4.5;
    steer += .44 * sin(time * .55 + (seed % 47));
    skyline(c, seed, horizon, time, bend);
    for (int y = (int)ceil(horizon); y < c.height; y++) {
        double distance = rise / (y + .5 - horizon);
        double center_x = road_center(c, distance, bend, bend2, steer);
        double width = road_width(c, distance);
        double along = distance + time * 21;
        int strip = (int)fmod(along / 3.8, 2);
        double haze = fmin(.94, distance * .009);
        for (int x = 0; x < c.width; x++) {
            double side = fabs((x + .5 - center_x) / width);
            uint32_t color = strip ? 0x203d39 : 0x203634;
            if (side < 1.0) {
                color = strip ? 0x45465a : 0x3d4053;
                if (side < .97 && fabs(side - .333) < .014 && strip)
                    color = 0xabafcf;
                else if (side > .96)
                    color = 0xf1ab79;
            } else if (side < 1.12) {
                color = strip ? 0x98526e : 0xd8a977;
            } else if (side < 1.17) {
                color = fract(along / 9) < .20 ? 0xadedff : 0x496b79;
            } else if (((int)floor(side * 8) + (int)floor(along)) % 9 == 0) {
                color = 0x2d5754;
            }
            put(c, x, y, blend(color, 0x5e465d, haze));
        }
    }
    traffic(c, seed, time, horizon, rise, bend, bend2, steer);
}

void draw_scene(Canvas canvas, Scene scene, uint32_t seed, double time, double steer) {
    if (scene == STATION)
        station(canvas, seed, time, steer);
    else
        circuit(canvas, seed, time, steer);
}
