/**
 * @file cpp-002-encoder-telemetry.cpp
 * @brief Platform-agnostic quadrature encoder telemetry controller (CPP-002).
 *
 * Demonstrates lexical coverage of fixed-width integers (int8_t..uint64_t),
 * all four integer bases (decimal, hexadecimal, binary, octal), C++14 digit
 * separators, integer literal suffixes (U, L, UL, LL, ULL), and boundary
 * literals with deterministic saturation and frame serialization.
 */

#include <cstdint>

// -----------------------------------------------------------------------------
// Telemetry Constants, Four Bases, Digit Separators & Boundary Literals
// -----------------------------------------------------------------------------
namespace cfg {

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

} // namespace cfg

// -----------------------------------------------------------------------------
// Platform-Agnostic Hardware Abstraction Layer (HAL)
// -----------------------------------------------------------------------------
namespace hal {

// Consume the next captured delta (+forward, -reverse, 0=empty).
int8_t encoder_read_delta();

// Copy the frame when the transport has capacity, without waiting.
bool telemetry_try_write(const uint8_t* frame, uint8_t length);
uint32_t uptime_ms();

} // namespace hal

// -----------------------------------------------------------------------------
// Encoder Telemetry Logic (Counting, Saturation & Frame Packing)
// -----------------------------------------------------------------------------
namespace app {

struct EncoderState {
    int32_t  position;
    int8_t   last_delta;
    uint8_t  status_flags;
    uint16_t mode_code;
    uint64_t total_pulses;
};

static EncoderState g_enc = {
    0L,
    0,
    0U,
    cfg::OCTAL_DEVICE_MODE,
    0ULL
};

static inline uint8_t abs_i8_to_u8(int8_t v) {
    // Safe conversion avoiding signed overflow on -128
    return (v < 0)
        ? static_cast<uint8_t>(static_cast<uint16_t>(0U) - static_cast<uint16_t>(v))
        : static_cast<uint8_t>(v);
}

void reset_encoder() {
    g_enc.position     = 0L;
    g_enc.last_delta   = 0;
    g_enc.status_flags = cfg::FLAG_ACTIVE;
    g_enc.mode_code    = cfg::OCTAL_DEVICE_MODE;
    g_enc.total_pulses = 0ULL;
}

void apply_pulse_delta(int8_t delta) {
    g_enc.last_delta = delta;

    // Reset transient direction and saturation flags, keep active flag
    uint8_t flags = cfg::FLAG_ACTIVE;
    if (delta < 0) {
        flags = static_cast<uint8_t>(flags | cfg::FLAG_DIR_REV);
    }

    // Accumulate total pulses without wraparound
    const uint64_t step_mag = static_cast<uint64_t>(abs_i8_to_u8(delta));
    if (g_enc.total_pulses <= (cfg::U64_MAX_BOUND - step_mag)) {
        g_enc.total_pulses += step_mag;
    } else {
        g_enc.total_pulses = cfg::U64_MAX_BOUND;
    }

    // Perform signed addition in 64-bit space to guarantee zero UB before clamping
    const int64_t next_pos = static_cast<int64_t>(g_enc.position) + static_cast<int64_t>(delta);

    if (next_pos > static_cast<int64_t>(cfg::POS_MAX)) {
        g_enc.position = cfg::POS_MAX;
        flags = static_cast<uint8_t>(flags | cfg::FLAG_SAT_HIGH);
    } else if (next_pos < static_cast<int64_t>(cfg::POS_MIN)) {
        g_enc.position = cfg::POS_MIN;
        flags = static_cast<uint8_t>(flags | cfg::FLAG_SAT_LOW);
    } else {
        g_enc.position = static_cast<int32_t>(next_pos);
    }

    g_enc.status_flags = flags;
}

void pack_telemetry_frame(uint8_t out_frame[cfg::FRAME_SIZE_BYTES]) {
    const uint32_t pos_bits = static_cast<uint32_t>(g_enc.position);

    out_frame[0] = cfg::FRAME_HEADER;
    out_frame[1] = g_enc.status_flags;
    out_frame[2] = static_cast<uint8_t>((pos_bits >> 24U) & 0xFFU);
    out_frame[3] = static_cast<uint8_t>((pos_bits >> 16U) & 0xFFU);
    out_frame[4] = static_cast<uint8_t>((pos_bits >> 8U)  & 0xFFU);
    out_frame[5] = static_cast<uint8_t>(pos_bits & 0xFFU);
    out_frame[6] = static_cast<uint8_t>(g_enc.last_delta);

    uint8_t checksum = 0U;
    for (uint8_t i = 0U; i < 7U; ++i) {
        checksum = static_cast<uint8_t>(checksum ^ out_frame[i]);
    }
    out_frame[7] = checksum;
}

} // namespace app

// -----------------------------------------------------------------------------
// Entry Points
// -----------------------------------------------------------------------------
static uint32_t g_last_publish_ms = 0UL;
static bool g_pending_frame = false;

void setup() {
    app::reset_encoder();
    g_last_publish_ms = hal::uptime_ms();
    g_pending_frame = false;
}

void loop() {
    const int8_t delta = hal::encoder_read_delta();
    if (delta != 0) {
        app::apply_pulse_delta(delta);
        g_pending_frame = true;
    }

    const uint32_t now_ms = hal::uptime_ms();
    if (g_pending_frame && (now_ms - g_last_publish_ms) >= cfg::PUBLISH_INTERVAL_MS) {
        uint8_t frame[cfg::FRAME_SIZE_BYTES];
        app::pack_telemetry_frame(frame);
        if (hal::telemetry_try_write(frame, cfg::FRAME_SIZE_BYTES)) {
            g_pending_frame = false;
            g_last_publish_ms = now_ms;
        }
    }
}
