
#include <stdio.h>
#include <string.h>
#include <stdbool.h>
#include <math.h>

typedef int FMOD_RESULT;
#define FMOD_OK 0

typedef struct {
    float amount;
    float rear_level;
    float position;
    float low_gain;
    float mid_gain;
    float high_gain;
    float low_crossover;
    float high_crossover;
    float front_gain;
    float rear_gain;
    float sub_gain;
    float reflection_gain;
    float crossfeed;
    float compressor_threshold;
    float compressor_ratio;
} CabinSettings;

/*
 * Target acoustic state updated on the game thread and smoothed sample-by-sample
 * on the FMOD mixer thread for click-free 360-degree head rotation.
 */
typedef struct {
    float delay_L[4];
    float delay_R[4];
    float low_gain_L[4];
    float low_gain_R[4];
    float high_gain_L[4];
    float high_gain_R[4];
    float sub_gain;
    float refl_gain_L;
    float refl_gain_R;
    float dry_blend;
} SpatialTargets;

#define CABIN_DELAY_MASK 4095
#define CABIN_DELAY_SIZE 4096

typedef struct {
    float front_L[CABIN_DELAY_SIZE];
    float front_R[CABIN_DELAY_SIZE];
    float rear_L[CABIN_DELAY_SIZE];
    float rear_R[CABIN_DELAY_SIZE];
    float sub_buf[CABIN_DELAY_SIZE];
    unsigned int write_pos;

    /* One-pole filter states (at 48 kHz) */
    float rear_lp_L;
    float rear_lp_R;
    float spk_lp[4];
    float sub_lp1;
    float sub_lp2;
    float refl_lp_L;
    float refl_lp_R;

    /* Smoothed per-sample parameters */
    SpatialTargets current;
    bool initialized;
} CabinDSPState;

/* Globals the extracted functions reference. */
static CabinSettings g_settings;
static SpatialTargets g_targets;
static CabinDSPState g_dsp_state;
static void cabin_log(const char *fmt, ...) { (void)fmt; }

static float clamp_float(float value, float minimum, float maximum) {
    if (value < minimum) return minimum;
    if (value > maximum) return maximum;
    return value;
}
static CabinSettings build_settings(const char *preset, float amount, float rear_level, float position) {
    amount = clamp_float(amount, 0.0f, 1.0f);
    rear_level = clamp_float(rear_level, 0.0f, 1.0f);
    position = clamp_float(position, -1.0f, 1.0f);
    if (!preset || !*preset) preset = "premium";

    CabinSettings settings = {
        .amount = amount,
        .rear_level = rear_level,
        .position = position,
        .low_gain = 1.6f * amount,
        .mid_gain = -0.6f * amount,
        .high_gain = -0.8f * amount,
        .low_crossover = 220.0f,
        .high_crossover = 5000.0f,
        .front_gain = 0.56f,
        .rear_gain = (0.28f + 0.34f * amount) * rear_level,
        .sub_gain = 0.24f * amount,
        .reflection_gain = 0.22f * amount,
        .crossfeed = 0.16f + 0.12f * amount,
        .compressor_threshold = -10.0f - (5.0f * amount),
        .compressor_ratio = 1.25f + (1.1f * amount)
    };

    if (strcmp(preset, "warm") == 0) {
        settings.low_gain = 2.6f * amount;
        settings.mid_gain = -0.4f * amount;
        settings.high_gain = -1.8f * amount;
        settings.front_gain = 0.52f;
        settings.rear_gain = (0.34f + 0.38f * amount) * rear_level;
        settings.sub_gain = 0.32f * amount;
        settings.reflection_gain = 0.25f * amount;
    } else if (strcmp(preset, "stock") == 0) {
        settings.low_gain = 2.8f * amount;
        settings.mid_gain = -1.5f * amount;
        settings.high_gain = -2.8f * amount;
        settings.front_gain = 0.62f;
        settings.rear_gain = (0.18f + 0.24f * amount) * rear_level;
        settings.sub_gain = 0.14f * amount;
        settings.reflection_gain = 0.28f * amount;
        settings.compressor_ratio = 1.5f + (1.4f * amount);
    } else if (strcmp(preset, "spatial") == 0) {
        settings.low_gain = 1.5f * amount;
        settings.mid_gain = -0.8f * amount;
        settings.high_gain = -0.6f * amount;
        settings.front_gain = 0.50f;
        settings.rear_gain = (0.38f + 0.44f * amount) * rear_level;
        settings.sub_gain = 0.28f * amount;
        settings.reflection_gain = 0.31f * amount;
        settings.crossfeed = 0.22f + 0.14f * amount;
    }

    return settings;
}

static inline float read_delay_frac(const float *buf, unsigned int write_pos, float delay_samples) {
    if (delay_samples < 1.0f) delay_samples = 1.0f;
    if (delay_samples > (float)(CABIN_DELAY_SIZE - 4)) delay_samples = (float)(CABIN_DELAY_SIZE - 4);
    int d_int = (int)delay_samples;
    float frac = delay_samples - (float)d_int;
    unsigned int idx0 = (write_pos - (unsigned int)d_int) & CABIN_DELAY_MASK;
    unsigned int idx1 = (idx0 - 1u) & CABIN_DELAY_MASK;
    return buf[idx0] + frac * (buf[idx1] - buf[idx0]);
}

/*
 * Real-time 48 kHz 3D Multi-Speaker Cabin DSP callback.
 * Simulates Front L/R (dash + door), Rear L/R (sleeper/B-pillar), Under-seat Sub,
 * and 4-tap cabin glass/wall reflections with continuous Binaural ITD & ILD.
 */
static FMOD_RESULT cabin_spatial_dsp_read(
    void *dsp_state,
    float *inbuffer,
    float *outbuffer,
    unsigned int length,
    int inchannels,
    int *outchannels
) {
    (void)dsp_state;
    if (outchannels) *outchannels = inchannels;
    if (!inbuffer || !outbuffer || inchannels < 1) return FMOD_OK;

    if (inchannels == 1) {
        memcpy(outbuffer, inbuffer, length * sizeof(float));
        return FMOD_OK;
    }

    CabinDSPState *st = &g_dsp_state;
    SpatialTargets tgt = g_targets;
    if (!st->initialized) {
        st->current = tgt;
        st->initialized = true;
    }

    /* Filter coefficients at 48 kHz:
     *   rear_alpha (~3.2 kHz): warm rear sleeper/B-pillar speaker cone roll-off
     *   split_alpha (~850 Hz): separates diffracting low/body from directional highs
     *   sub_alpha (~115 Hz):   under-seat / sleeper subwoofer crossover
     *   refl_alpha (~2.5 kHz): cabin upholstery / glass reflection damping
     */
    const float rear_alpha = 0.34f;
    const float split_alpha = 0.105f;
    const float sub_alpha = 0.015f;
    const float refl_alpha = 0.28f;
    const float smooth = 0.0025f;
    const float cross = g_settings.crossfeed;

    for (unsigned int i = 0; i < length; i++) {
        float in_L = inbuffer[i * inchannels + 0];
        float in_R = inbuffer[i * inchannels + 1];

        /* Smoothly interpolate spatial targets sample-by-sample (click-free head turns). */
        for (int s = 0; s < 4; s++) {
            st->current.delay_L[s]     += smooth * (tgt.delay_L[s]     - st->current.delay_L[s]);
            st->current.delay_R[s]     += smooth * (tgt.delay_R[s]     - st->current.delay_R[s]);
            st->current.low_gain_L[s]  += smooth * (tgt.low_gain_L[s]  - st->current.low_gain_L[s]);
            st->current.low_gain_R[s]  += smooth * (tgt.low_gain_R[s]  - st->current.low_gain_R[s]);
            st->current.high_gain_L[s] += smooth * (tgt.high_gain_L[s] - st->current.high_gain_L[s]);
            st->current.high_gain_R[s] += smooth * (tgt.high_gain_R[s] - st->current.high_gain_R[s]);
        }
        st->current.sub_gain    += smooth * (tgt.sub_gain    - st->current.sub_gain);
        st->current.refl_gain_L += smooth * (tgt.refl_gain_L - st->current.refl_gain_L);
        st->current.refl_gain_R += smooth * (tgt.refl_gain_R - st->current.refl_gain_R);
        st->current.dry_blend   += smooth * (tgt.dry_blend   - st->current.dry_blend);

        unsigned int wp = st->write_pos;

        /* 1. Feed Front Left & Front Right speaker buffers. */
        st->front_L[wp] = in_L;
        st->front_R[wp] = in_R;

        /* 2. Feed Rear Left & Rear Right sleeper/cabin speaker buffers with warm contour + acoustic cross-blend. */
        float rear_src_L = in_L * (1.0f - cross) + in_R * cross;
        float rear_src_R = in_R * (1.0f - cross) + in_L * cross;
        st->rear_lp_L += rear_alpha * (rear_src_L - st->rear_lp_L);
        st->rear_lp_R += rear_alpha * (rear_src_R - st->rear_lp_R);
        st->rear_L[wp] = st->rear_lp_L + 0.55f * (rear_src_L - st->rear_lp_L);
        st->rear_R[wp] = st->rear_lp_R + 0.55f * (rear_src_R - st->rear_lp_R);

        /* 3. Feed Under-Seat / Bunk Subwoofer (2nd-order 115 Hz low-pass). */
        float mono = 0.5f * (in_L + in_R);
        st->sub_lp1 += sub_alpha * (mono - st->sub_lp1);
        st->sub_lp2 += sub_alpha * (st->sub_lp1 - st->sub_lp2);
        st->sub_buf[wp] = st->sub_lp2;

        /* 4. Render all 4 physical speakers (FL=0, FR=1, RL=2, RR=3) with Binaural ITD & 2-band ILD. */
        const float *spk_bufs[4] = { st->front_L, st->front_R, st->rear_L, st->rear_R };
        float ear_L = 0.0f;
        float ear_R = 0.0f;

        for (int s = 0; s < 4; s++) {
            float sample_L = read_delay_frac(spk_bufs[s], wp, st->current.delay_L[s]);
            float sample_R = read_delay_frac(spk_bufs[s], wp, st->current.delay_R[s]);

            /* Update speaker low/body crossover state (~850 Hz). */
            float avg_s = 0.5f * (sample_L + sample_R);
            st->spk_lp[s] += split_alpha * (avg_s - st->spk_lp[s]);
            float low_s = st->spk_lp[s];
            float high_L = sample_L - low_s;
            float high_R = sample_R - low_s;

            ear_L += low_s * st->current.low_gain_L[s] + high_L * st->current.high_gain_L[s];
            ear_R += low_s * st->current.low_gain_R[s] + high_R * st->current.high_gain_R[s];
        }

        /* 5. Add Under-Seat Subwoofer (~2.8 ms propagation delay = 134 samples). */
        float sub_sig = st->sub_buf[(wp - 134u) & CABIN_DELAY_MASK] * st->current.sub_gain;
        ear_L += sub_sig;
        ear_R += sub_sig;

        /* 6. 4-Tap Cabin Early Reflections (Windshield 11.5ms, Side Glass 18.8ms, Roof 28.1ms, Sleeper Wall 41.2ms). */
        float tap1_L = st->front_L[(wp - 552u)  & CABIN_DELAY_MASK];
        float tap1_R = st->front_R[(wp - 576u)  & CABIN_DELAY_MASK];
        float tap2_L = st->front_R[(wp - 902u)  & CABIN_DELAY_MASK];
        float tap2_R = st->front_L[(wp - 936u)  & CABIN_DELAY_MASK];
        float tap3_L = st->rear_L[(wp - 1348u)  & CABIN_DELAY_MASK];
        float tap3_R = st->rear_R[(wp - 1392u)  & CABIN_DELAY_MASK];
        float tap4_L = st->rear_R[(wp - 1940u)  & CABIN_DELAY_MASK];
        float tap4_R = st->rear_L[(wp - 1996u)  & CABIN_DELAY_MASK];

        float raw_refl_L = 0.40f * tap1_L + 0.30f * tap2_L + 0.20f * tap3_L + 0.14f * tap4_L;
        float raw_refl_R = 0.40f * tap1_R + 0.30f * tap2_R + 0.20f * tap3_R + 0.14f * tap4_R;
        st->refl_lp_L += refl_alpha * (raw_refl_L - st->refl_lp_L);
        st->refl_lp_R += refl_alpha * (raw_refl_R - st->refl_lp_R);

        ear_L += st->refl_lp_L * st->current.refl_gain_L;
        ear_R += st->refl_lp_R * st->current.refl_gain_R;

        /* Blend with dry signal when Cabin Effect slider is lowered toward 0. */
        float dry = st->current.dry_blend;
        float wet = 1.0f - dry;
        float out_L = dry * in_L + wet * ear_L;
        float out_R = dry * in_R + wet * ear_R;

        outbuffer[i * inchannels + 0] = out_L;
        outbuffer[i * inchannels + 1] = out_R;
        for (int c = 2; c < inchannels; c++) {
            outbuffer[i * inchannels + c] = inbuffer[i * inchannels + c];
        }

        st->write_pos = (wp + 1u) & CABIN_DELAY_MASK;
    }

    return FMOD_OK;
}

static void compute_spatial_targets(float rot_rad, float cabin_out, float wnd_left, float wnd_right) {
    CabinSettings s = g_settings;
    float pos = s.position;
    float window_open = 0.5f * (wnd_left + wnd_right);
    float exterior_atten = 1.0f - 0.55f * cabin_out;

    /*
     * Physical speaker azimuths (radians) around the driver's seat in cabin coordinates:
     *   0: Front Left  (FL) — driver door / A-pillar (-33 deg)
     *   1: Front Right (FR) — passenger dash / door (+50 deg, further across cab)
     *   2: Rear Left   (RL) — sleeper / rear B-pillar behind driver (-136 deg)
     *   3: Rear Right  (RR) — sleeper / rear B-pillar behind passenger (+140 deg)
     */
    const float spk_angles[4] = {
        -0.58f + (0.28f * pos),
        +0.87f + (0.28f * pos),
        -2.37f + (0.14f * pos),
        +2.44f + (0.14f * pos)
    };

    /*
     * Base acoustic propagation delays in samples at 48 kHz (1 ms = 48 samples):
     *   FL is closest (~0.95 ms), FR is across the dash (~2.35 ms),
     *   RL is behind driver (~3.55 ms), RR is diagonally behind in sleeper (~4.85 ms).
     *   Shifting Dashboard Position left/right shifts the FL vs. FR arrival time!
     */
    const float base_delays[4] = {
        46.0f  + (28.0f * pos),
        113.0f - (28.0f * pos),
        170.0f + (14.0f * pos),
        232.0f - (14.0f * pos)
    };

    const float base_gains[4] = {
        s.front_gain * (1.02f - 0.10f * pos) * exterior_atten,
        s.front_gain * (0.92f + 0.10f * pos) * exterior_atten,
        s.rear_gain  * (0.98f - 0.06f * pos) * exterior_atten,
        s.rear_gain  * (0.90f + 0.06f * pos) * exterior_atten
    };

    SpatialTargets next;
    memset(&next, 0, sizeof(next));

    for (int k = 0; k < 4; k++) {
        /* Angle of speaker k relative to driver's nose:
         * Turning head left (rot_rad < 0) increases rel_angle -> shifts sound toward right ear (+).
         * Turning head right (rot_rad > 0) decreases rel_angle -> shifts sound toward left ear (-).
         */
        float rel_angle = spk_angles[k] - rot_rad;
        float az = sinf(rel_angle);        /* -1 = directly left ear, +1 = directly right ear */
        float front_cos = cosf(rel_angle); /* +1 = directly in front of face, -1 = directly behind head */

        /* Binaural Interaural Time Difference (ITD): +/- 15 samples (~0.62 ms interaural span). */
        float itd = 15.0f * az;
        next.delay_L[k] = base_delays[k] + itd;
        next.delay_R[k] = base_delays[k] - itd;

        /* Pinna front/back directivity: sound sources in front of the face have full treble presence;
         * sound sources behind the head have natural pinna high-frequency rolloff.
         * Turning your head toward the rear speakers brings their front_cos > 0, opening them up!
         */
        float front_factor = 0.5f * (1.0f + front_cos); /* 0 behind head, 1 in front of face */
        float pinna_high = 0.56f + 0.44f * front_factor;
        float pinna_low  = 0.86f + 0.14f * front_factor;

        /* Binaural Head-Shadowing (ILD):
         * Low frequencies (< 850 Hz) diffract around the head (mild ILD).
         * High frequencies (> 850 Hz) are strongly shadowed by the head on the opposite ear.
         */
        float pan_strength = 0.55f + 0.35f * s.amount;
        float low_ild_L  = clamp_float(1.0f - (0.34f * pan_strength * az), 0.45f, 1.35f);
        float low_ild_R  = clamp_float(1.0f + (0.34f * pan_strength * az), 0.45f, 1.35f);
        float high_ild_L = clamp_float(1.0f - (0.78f * pan_strength * az), 0.16f, 1.55f);
        float high_ild_R = clamp_float(1.0f + (0.78f * pan_strength * az), 0.16f, 1.55f);

        next.low_gain_L[k]  = base_gains[k] * pinna_low  * low_ild_L;
        next.low_gain_R[k]  = base_gains[k] * pinna_low  * low_ild_R;
        next.high_gain_L[k] = base_gains[k] * pinna_high * high_ild_L;
        next.high_gain_R[k] = base_gains[k] * pinna_high * high_ild_R;
    }

    /* Under-seat subwoofer loses cabin pressure when windows or doors/camera are open. */
    float cabin_seal = clamp_float(1.0f - 0.45f * window_open - 0.65f * cabin_out, 0.15f, 1.0f);
    next.sub_gain = s.sub_gain * cabin_seal;

    /* Asymmetric side-glass reflections: rolling down left window reduces left glass reflection. */
    float refl_seal_L = clamp_float(1.0f - 0.55f * wnd_left  - 0.70f * cabin_out, 0.10f, 1.0f);
    float refl_seal_R = clamp_float(1.0f - 0.55f * wnd_right - 0.70f * cabin_out, 0.10f, 1.0f);
    next.refl_gain_L = s.reflection_gain * refl_seal_L;
    next.refl_gain_R = s.reflection_gain * refl_seal_R;

    /* Dry blend only when user lowers Cabin Effect below 25%. */
    next.dry_blend = clamp_float(1.0f - (s.amount * 1.15f), 0.0f, 0.80f);

    g_targets = next;
}

/* ================= golden vector generation ================= */

static unsigned int lcg_state = 0x12345678u;
static float lcg_f32(void) {
    lcg_state = lcg_state * 1664525u + 1013904223u;
    return (float)((lcg_state >> 8) & 0xFFFF) / 65535.0f * 2.0f - 1.0f;
}

static void emit_settings(const char *name, const char *preset, float amount, float rear, float pos) {
    CabinSettings s = build_settings(preset, amount, rear, pos);
    printf("  GoldenSettings { name: \"%s\", s: CabinSettings {\n", name);
    printf("    amount: %.9e, rear_level: %.9e, position: %.9e,\n", s.amount, s.rear_level, s.position);
    printf("    low_gain: %.9e, mid_gain: %.9e, high_gain: %.9e,\n", s.low_gain, s.mid_gain, s.high_gain);
    printf("    low_crossover: %.9e, high_crossover: %.9e,\n", s.low_crossover, s.high_crossover);
    printf("    front_gain: %.9e, rear_gain: %.9e, sub_gain: %.9e,\n", s.front_gain, s.rear_gain, s.sub_gain);
    printf("    reflection_gain: %.9e, crossfeed: %.9e,\n", s.reflection_gain, s.crossfeed);
    printf("    compressor_threshold: %.9e, compressor_ratio: %.9e } },\n", s.compressor_threshold, s.compressor_ratio);
}

static void emit_targets(const char *name, const char *preset, float amount, float rear, float pos,
                         float rot, float out, float wl, float wr) {
    g_settings = build_settings(preset, amount, rear, pos);
    compute_spatial_targets(rot, out, wl, wr);
    SpatialTargets t = g_targets;
    printf("  GoldenTargets { name: \"%s\",\n", name);
    printf("    t: SpatialTargets {\n");
    printf("    delay_l: [%.9e, %.9e, %.9e, %.9e],\n", t.delay_L[0], t.delay_L[1], t.delay_L[2], t.delay_L[3]);
    printf("    delay_r: [%.9e, %.9e, %.9e, %.9e],\n", t.delay_R[0], t.delay_R[1], t.delay_R[2], t.delay_R[3]);
    printf("    low_gain_l: [%.9e, %.9e, %.9e, %.9e],\n", t.low_gain_L[0], t.low_gain_L[1], t.low_gain_L[2], t.low_gain_L[3]);
    printf("    low_gain_r: [%.9e, %.9e, %.9e, %.9e],\n", t.low_gain_R[0], t.low_gain_R[1], t.low_gain_R[2], t.low_gain_R[3]);
    printf("    high_gain_l: [%.9e, %.9e, %.9e, %.9e],\n", t.high_gain_L[0], t.high_gain_L[1], t.high_gain_L[2], t.high_gain_L[3]);
    printf("    high_gain_r: [%.9e, %.9e, %.9e, %.9e],\n", t.high_gain_R[0], t.high_gain_R[1], t.high_gain_R[2], t.high_gain_R[3]);
    printf("    sub_gain: %.9e, refl_gain_l: %.9e, refl_gain_r: %.9e, dry_blend: %.9e } },\n",
           t.sub_gain, t.refl_gain_L, t.refl_gain_R, t.dry_blend);
}

static void emit_dsp(const char *name, const char *preset, float amount, float rear, float pos,
                     float rot, float out, float wl, float wr, int frames) {
    g_settings = build_settings(preset, amount, rear, pos);
    compute_spatial_targets(rot, out, wl, wr);
    memset(&g_dsp_state, 0, sizeof(g_dsp_state));
    g_dsp_state.current = g_targets;
    g_dsp_state.initialized = true;
    printf("  GoldenDsp { name: \"%s\", out: &[\n", name);
    for (int i = 0; i < frames; i++) {
        float ib[2] = { lcg_f32(), lcg_f32() };
        float ob[2];
        int oc = 0;
        cabin_spatial_dsp_read(NULL, ib, ob, 1, 2, &oc);
        printf("    [%.9e, %.9e, %.9e, %.9e],\n", ib[0], ib[1], ob[0], ob[1]);
    }
    printf("  ] },\n");
}

int main(void) {
    printf("// @generated by golden_gen.c from LiveCabinDSP.c — do not edit by hand\n");
    printf("use cabin_dsp::settings::CabinSettings;\n");
    printf("use cabin_dsp::spatial::SpatialTargets;\n");
    printf("pub struct GoldenSettings { pub name: &'static str, pub s: CabinSettings }\n");
    printf("pub struct GoldenTargets { pub name: &'static str, pub t: SpatialTargets }\n");
    printf("pub struct GoldenDsp { pub name: &'static str, pub out: &'static [[f32; 4]] }\n\n");
    printf("pub static GOLDEN_SETTINGS: &[GoldenSettings] = &[\n");
    emit_settings("premium_default", "premium", 0.72f, 0.75f, 0.12f);
    emit_settings("warm_max", "warm", 1.0f, 1.0f, 0.0f);
    emit_settings("stock_min", "stock", 0.0f, 0.0f, -1.0f);
    emit_settings("spatial_mid", "spatial", 0.5f, 0.4f, 0.3f);
    printf("];\n\n");
    printf("pub static GOLDEN_TARGETS: &[GoldenTargets] = &[\n");
    emit_targets("rot0", "premium", 0.72f, 0.75f, 0.12f, 0.0f, 0.0f, 0.0f, 0.0f);
    emit_targets("rot_left", "premium", 0.72f, 0.75f, 0.12f, -1.2f, 0.0f, 0.0f, 0.0f);
    emit_targets("rot_right_windows", "spatial", 0.9f, 1.0f, -0.4f, 2.4f, 0.5f, 1.0f, 0.25f);
    emit_targets("lean_out", "warm", 1.0f, 0.5f, 0.0f, 0.6f, 1.0f, 0.5f, 0.5f);
    printf("];\n\n");
    printf("pub static GOLDEN_DSP: &[GoldenDsp] = &[\n");
    emit_dsp("prem_64", "premium", 0.72f, 0.75f, 0.12f, 0.0f, 0.0f, 0.0f, 0.0f, 64);
    emit_dsp("spat_128_rot", "spatial", 0.9f, 1.0f, -0.4f, 1.8f, 0.0f, 0.3f, 0.0f, 128);
    printf("];\n");
    return 0;
}
