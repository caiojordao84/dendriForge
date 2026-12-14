/**
 * @file cpp-022-arduino-tinyml-inference.cpp
 * @brief Arduino Uno profile for quantized TinyML acoustic predictive maintenance (CPP-022).
 *
 * Receives 8-byte signed MFE FeatureVector frames over Serial (9600 bps, 8N1),
 * executes deterministic integer-only inference, drives class/alert LEDs on D8..D10,
 * and replies with 6 bytes: [class_id, alert_flag, y0, y1, y2, y3].
 */

#include <Arduino.h>
#include <stddef.h>
#include <stdint.h>

constexpr size_t INPUT_SIZE = 8U;
constexpr size_t HIDDEN_SIZE = 6U;
constexpr size_t OUTPUT_SIZE = 4U;

constexpr uint8_t SCALE_SHIFT_1 = 7U;
constexpr uint8_t SCALE_SHIFT_2 = 7U;

enum class MotorClass : uint8_t {
    Normal = 0U,
    Anomaly_1 = 1U,
    Anomaly_2 = 2U,
    Noise = 3U
};

constexpr uint8_t PIN_CLASS_BIT0 = 8U; // PB0
constexpr uint8_t PIN_CLASS_BIT1 = 9U; // PB1
constexpr uint8_t PIN_ALERT_LED = 10U; // PB2

struct alignas(4) FeatureVector {
    int8_t bands[INPUT_SIZE];
};

struct alignas(4) ModelWeights {
    int8_t w1[HIDDEN_SIZE][INPUT_SIZE];
    int32_t b1[HIDDEN_SIZE];
    int8_t w2[OUTPUT_SIZE][HIDDEN_SIZE];
    int32_t b2[OUTPUT_SIZE];
};

struct alignas(4) InferenceResult {
    int8_t logits[OUTPUT_SIZE];
    MotorClass predicted;
    bool alert_active;
};

struct alignas(4) GoldenVector {
    FeatureVector input;
    int8_t expected_logits[OUTPUT_SIZE];
    MotorClass expected_class;
    bool expected_alert;
};

constexpr ModelWeights k_model_weights = {
    {
        { 60,  50,  40,  30, -20, -20, -20, -20},
        {-10, -10,  10,  10,  80,  70, -15, -15},
        {-10, -10, -10, -10,  10,  10,  85,  80},
        {-30, -30, -25, -25, -25, -25, -25, -25},
        { 20,  20,  50,  40,  40,  30, -30, -30},
        {-25, -25, -20, -10,  30,  40,  60,  60}
    },
    {0, 0, 0, 6400, 0, 0},
    {
        { 90, -50, -60, -20,  45, -45},
        {-35,  95, -40, -30,  30,  25},
        {-45, -35, 100, -30, -25,  55},
        {-40, -40, -40, 110, -20, -30}
    },
    {0, 0, 0, 0}
};

static_assert(sizeof(int8_t) == 1U, "int8_t must be 1 byte");
static_assert(sizeof(k_model_weights.w1) == 48U, "W1 table must be 48 bytes (6x8)");
static_assert(sizeof(k_model_weights.w2) == 24U, "W2 table must be 24 bytes (4x6)");
static_assert(sizeof(ModelWeights) == 112U, "ModelWeights layout size mismatch");
static_assert(alignof(FeatureVector) >= 4U, "FeatureVector must be at least 4-byte aligned");
static_assert(alignof(ModelWeights) >= 4U, "ModelWeights must be at least 4-byte aligned");
static_assert(alignof(InferenceResult) >= 4U, "InferenceResult must be at least 4-byte aligned");
static_assert(SCALE_SHIFT_1 > 0U && SCALE_SHIFT_1 <= 15U, "SCALE_SHIFT_1 must be in [1, 15]");
static_assert(SCALE_SHIFT_2 > 0U && SCALE_SHIFT_2 <= 15U, "SCALE_SHIFT_2 must be in [1, 15]");

[[maybe_unused]] constexpr size_t MODEL_WEIGHTS_BYTES = sizeof(ModelWeights);
[[maybe_unused]] constexpr size_t W1_BYTES = sizeof(k_model_weights.w1);
[[maybe_unused]] constexpr size_t W2_BYTES = sizeof(k_model_weights.w2);
[[maybe_unused]] constexpr size_t FEATURE_ALIGN_BYTES = alignof(FeatureVector);

constexpr GoldenVector GV_NORMAL = {
    {{90, 80, 70, 60, 5, 5, 0, 0}},
    {101, -10, -53, -46},
    MotorClass::Normal,
    false
};

constexpr GoldenVector GV_ANOMALY_1 = {
    {{40, 35, 30, 25, 100, 95, 15, 10}},
    {-31, 99, -15, -68},
    MotorClass::Anomaly_1,
    true
};

constexpr GoldenVector GV_ANOMALY_2 = {
    {{35, 30, 20, 15, 30, 35, 110, 105}},
    {-99, -12, 127, -67},
    MotorClass::Anomaly_2,
    true
};

constexpr GoldenVector GV_NOISE = {
    {{4, -3, 2, -2, 3, -4, 2, -1}},
    {-8, -12, -11, 42},
    MotorClass::Noise,
    false
};

[[maybe_unused]] constexpr GoldenVector k_golden_vectors[OUTPUT_SIZE] = {
    GV_NORMAL,
    GV_ANOMALY_1,
    GV_ANOMALY_2,
    GV_NOISE
};

[[nodiscard]] constexpr int32_t requantize_round(int32_t acc, uint8_t shift) {
    const int32_t half = static_cast<int32_t>(1) << (shift - 1U);
    const int32_t div = static_cast<int32_t>(1) << shift;
    return (acc >= 0) ? ((acc + half) / div) : ((acc - half) / div);
}

[[nodiscard]] constexpr int8_t clamp_relu_i8(int32_t v) {
    if (v <= 0) {
        return 0;
    }
    if (v >= 127) {
        return 127;
    }
    return static_cast<int8_t>(v);
}

[[nodiscard]] constexpr int8_t clamp_i8(int32_t v) {
    if (v <= -128) {
        return -128;
    }
    if (v >= 127) {
        return 127;
    }
    return static_cast<int8_t>(v);
}

[[nodiscard]] constexpr bool is_anomaly_class(MotorClass cls) {
    return cls == MotorClass::Anomaly_1 || cls == MotorClass::Anomaly_2;
}

[[nodiscard]] constexpr MotorClass classify_motor(const int8_t logits[OUTPUT_SIZE]) {
    size_t best_idx = 0U;
    int8_t best_val = logits[0];
    for (size_t i = 1U; i < OUTPUT_SIZE; ++i) {
        if (logits[i] > best_val) {
            best_val = logits[i];
            best_idx = i;
        }
    }
    return static_cast<MotorClass>(best_idx);
}

[[nodiscard]] constexpr InferenceResult run_inference(const FeatureVector& input) {
    int8_t hidden[HIDDEN_SIZE] = {};
    for (size_t j = 0U; j < HIDDEN_SIZE; ++j) {
        int32_t acc = k_model_weights.b1[j];
        for (size_t i = 0U; i < INPUT_SIZE; ++i) {
            acc += static_cast<int32_t>(k_model_weights.w1[j][i]) *
                   static_cast<int32_t>(input.bands[i]);
        }
        hidden[j] = clamp_relu_i8(requantize_round(acc, SCALE_SHIFT_1));
    }

    InferenceResult result = {{0, 0, 0, 0}, MotorClass::Normal, false};
    for (size_t k = 0U; k < OUTPUT_SIZE; ++k) {
        int32_t acc = k_model_weights.b2[k];
        for (size_t j = 0U; j < HIDDEN_SIZE; ++j) {
            acc += static_cast<int32_t>(k_model_weights.w2[k][j]) *
                   static_cast<int32_t>(hidden[j]);
        }
        result.logits[k] = clamp_i8(requantize_round(acc, SCALE_SHIFT_2));
    }

    result.predicted = classify_motor(result.logits);
    result.alert_active = is_anomaly_class(result.predicted);
    return result;
}

namespace {

FeatureVector rx_vector = {};
size_t rx_count = 0U;

void apply_gpio_outputs(const InferenceResult& res) {
    const uint8_t cls = static_cast<uint8_t>(res.predicted);
    digitalWrite(PIN_CLASS_BIT0, ((cls & 0x01U) != 0U) ? HIGH : LOW);
    digitalWrite(PIN_CLASS_BIT1, ((cls & 0x02U) != 0U) ? HIGH : LOW);
    digitalWrite(PIN_ALERT_LED, res.alert_active ? HIGH : LOW);
}

} // namespace

void setup() {
    pinMode(PIN_CLASS_BIT0, OUTPUT);
    pinMode(PIN_CLASS_BIT1, OUTPUT);
    pinMode(PIN_ALERT_LED, OUTPUT);
    digitalWrite(PIN_CLASS_BIT0, LOW);
    digitalWrite(PIN_CLASS_BIT1, LOW);
    digitalWrite(PIN_ALERT_LED, LOW);
    Serial.begin(9600);
}

void loop() {
    while (Serial.available() > 0) {
        const int raw = Serial.read();
        if (raw < 0) {
            break;
        }
        rx_vector.bands[rx_count++] = static_cast<int8_t>(static_cast<uint8_t>(raw));
        if (rx_count == INPUT_SIZE) {
            rx_count = 0U;
            const InferenceResult res = run_inference(rx_vector);
            apply_gpio_outputs(res);
            const uint8_t tx[6] = {
                static_cast<uint8_t>(res.predicted),
                static_cast<uint8_t>(res.alert_active ? 1U : 0U),
                static_cast<uint8_t>(res.logits[0]),
                static_cast<uint8_t>(res.logits[1]),
                static_cast<uint8_t>(res.logits[2]),
                static_cast<uint8_t>(res.logits[3])
            };
            Serial.write(tx, sizeof(tx));
        }
    }
}
