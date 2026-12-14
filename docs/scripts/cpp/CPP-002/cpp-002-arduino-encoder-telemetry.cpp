/**
 * @file cpp-002-arduino-encoder-telemetry.cpp
 * @brief Arduino-targeted quadrature encoder telemetry controller (CPP-002).
 *
 * Mirrors the deterministic counting, saturation, frame serialization, and
 * lexical coverage of cpp-002-encoder-telemetry.cpp (fixed-width integers,
 * four integer bases, digit separators, literal suffixes, and boundary
 * literals) using the standard Arduino core API.
 */

#include <Arduino.h>
#include <stdint.h>
#include <util/atomic.h>

// -----------------------------------------------------------------------------
// Hardware Pins & Protocol Constants (Four Bases, Separators & Boundaries)
// -----------------------------------------------------------------------------
constexpr uint8_t  ENC_PIN_A         = 2U;
constexpr uint8_t  ENC_PIN_B         = 3U;

// Frame protocol constants (hexadecimal, octal, binary, decimal)
constexpr uint8_t  FRAME_HEADER      = 0xAAU;
constexpr uint8_t  FRAME_SIZE_BYTES  = 8U;
constexpr uint16_t OCTAL_DEVICE_MODE = 07'55U;          // Octal literal with separator (493 dec)
constexpr uint32_t TELEMETRY_BAUD    = 115'200UL;       // Decimal with separator and UL suffix
constexpr uint32_t PUBLISH_INTERVAL_MS = 5UL;

// Status flag bitmasks (binary literals with separators)
constexpr uint8_t FLAG_ACTIVE        = 0b0000'0001U;
constexpr uint8_t FLAG_DIR_REV       = 0b0000'0010U;
constexpr uint8_t FLAG_SAT_HIGH      = 0b0000'0100U;
constexpr uint8_t FLAG_SAT_LOW       = 0b0000'1000U;

// Saturation boundaries for encoder position (16-bit signed range stored in int32_t)
constexpr int32_t POS_MIN            = -32'768L;
constexpr int32_t POS_MAX            = 32'767L;

// Explicit width boundary reference literals (lexical boundary coverage)
constexpr int8_t   I8_MIN_BOUND      = -128;
constexpr int8_t   I8_MAX_BOUND      = 127;
constexpr int16_t  I16_MAX_BOUND     = 32'767;
constexpr uint16_t U16_MAX_BOUND     = 0xFF'FFU;
constexpr int32_t  I32_MAX_BOUND     = 2'147'483'647L;
constexpr uint32_t U32_MAX_BOUND     = 0xFFFF'FFFFUL;
constexpr int64_t  I64_MAX_BOUND     = 9'223'372'036'854'775'807LL;
constexpr uint64_t U64_MAX_BOUND     = 0xFFFF'FFFF'FFFF'FFFFULL;

// -----------------------------------------------------------------------------
// Encoder Telemetry State
// -----------------------------------------------------------------------------
struct EncoderState {
    int32_t  position;
    int8_t   last_delta;
    uint8_t  status_flags;
    uint16_t mode_code;
    uint64_t total_pulses;
};

static volatile EncoderState g_enc = {
    0L,
    0,
    0U,
    OCTAL_DEVICE_MODE,
    0ULL
};

struct TelemetrySnapshot {
    uint32_t position_bits;
    int8_t last_delta;
    uint8_t status_flags;
};

static volatile bool g_pending_frame = false;
static uint32_t g_last_publish_ms = 0UL;

static inline uint8_t abs_i8_to_u8(int8_t v) {
    // Safe conversion avoiding signed overflow on -128
    return (v < 0)
        ? static_cast<uint8_t>(static_cast<uint16_t>(0U) - static_cast<uint16_t>(v))
        : static_cast<uint8_t>(v);
}

static void apply_pulse_delta(int8_t delta) {
    g_enc.last_delta = delta;

    uint8_t flags = FLAG_ACTIVE;
    if (delta < 0) {
        flags = static_cast<uint8_t>(flags | FLAG_DIR_REV);
    }

    const uint64_t step_mag = static_cast<uint64_t>(abs_i8_to_u8(delta));
    if (g_enc.total_pulses <= (U64_MAX_BOUND - step_mag)) {
        g_enc.total_pulses = g_enc.total_pulses + step_mag;
    } else {
        g_enc.total_pulses = U64_MAX_BOUND;
    }

    const int64_t next_pos = static_cast<int64_t>(g_enc.position) + static_cast<int64_t>(delta);

    if (next_pos > static_cast<int64_t>(POS_MAX)) {
        g_enc.position = POS_MAX;
        flags = static_cast<uint8_t>(flags | FLAG_SAT_HIGH);
    } else if (next_pos < static_cast<int64_t>(POS_MIN)) {
        g_enc.position = POS_MIN;
        flags = static_cast<uint8_t>(flags | FLAG_SAT_LOW);
    } else {
        g_enc.position = static_cast<int32_t>(next_pos);
    }

    g_enc.status_flags = flags;
}

static void on_encoder_rise() {
    const int8_t delta = digitalRead(ENC_PIN_B) == LOW ? 1 : -1;
    apply_pulse_delta(delta);
    g_pending_frame = true;
}

static void pack_telemetry_frame(uint8_t out_frame[FRAME_SIZE_BYTES],
                                 const TelemetrySnapshot& snapshot) {
    const uint32_t pos_bits = snapshot.position_bits;

    out_frame[0] = FRAME_HEADER;
    out_frame[1] = snapshot.status_flags;
    out_frame[2] = static_cast<uint8_t>((pos_bits >> 24U) & 0xFFU);
    out_frame[3] = static_cast<uint8_t>((pos_bits >> 16U) & 0xFFU);
    out_frame[4] = static_cast<uint8_t>((pos_bits >> 8U)  & 0xFFU);
    out_frame[5] = static_cast<uint8_t>(pos_bits & 0xFFU);
    out_frame[6] = static_cast<uint8_t>(snapshot.last_delta);

    uint8_t checksum = 0U;
    for (uint8_t i = 0U; i < 7U; ++i) {
        checksum = static_cast<uint8_t>(checksum ^ out_frame[i]);
    }
    out_frame[7] = checksum;
}

// -----------------------------------------------------------------------------
// Arduino Entry Points
// -----------------------------------------------------------------------------
void setup() {
    pinMode(ENC_PIN_A, INPUT_PULLUP);
    pinMode(ENC_PIN_B, INPUT_PULLUP);
    Serial.begin(TELEMETRY_BAUD);

    g_enc.position     = 0L;
    g_enc.last_delta   = 0;
    g_enc.status_flags = FLAG_ACTIVE;
    g_enc.mode_code    = OCTAL_DEVICE_MODE;
    g_enc.total_pulses = 0ULL;
    g_last_publish_ms  = millis();
    g_pending_frame    = false;
    attachInterrupt(digitalPinToInterrupt(ENC_PIN_A), on_encoder_rise, RISING);
}

void loop() {
    const uint32_t now_ms = millis();
    if (!g_pending_frame || (now_ms - g_last_publish_ms) < PUBLISH_INTERVAL_MS ||
        Serial.availableForWrite() < FRAME_SIZE_BYTES) {
        return;
    }

    TelemetrySnapshot snapshot;
    ATOMIC_BLOCK(ATOMIC_RESTORESTATE) {
        snapshot.position_bits = static_cast<uint32_t>(g_enc.position);
        snapshot.last_delta = g_enc.last_delta;
        snapshot.status_flags = g_enc.status_flags;
        g_pending_frame = false;
    }
    uint8_t frame[FRAME_SIZE_BYTES];
    pack_telemetry_frame(frame, snapshot);
    Serial.write(frame, FRAME_SIZE_BYTES);
    g_last_publish_ms = now_ms;
}
