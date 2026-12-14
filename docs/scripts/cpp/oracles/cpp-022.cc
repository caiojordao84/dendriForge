#include "../CPP-022/cpp-022-tinyml-inference.cpp"

#include <cassert>
#include <stddef.h>
#include <stdint.h>

namespace {

bool g_pin_output[16] = {};
bool g_pin_state[16] = {};

FeatureVector g_rx_queue[8] = {};
size_t g_rx_head = 0U;
size_t g_rx_tail = 0U;

void push_feature(const FeatureVector& v) {
    assert(g_rx_tail < 8U);
    g_rx_queue[g_rx_tail++] = v;
}

void reset_sim() {
    for (size_t i = 0U; i < 16U; ++i) {
        g_pin_output[i] = false;
        g_pin_state[i] = false;
    }
    g_rx_head = 0U;
    g_rx_tail = 0U;
    setup();
}

// Scenario 1: Compile-time memory budget and alignment checks.
static_assert(W1_BYTES == 48U, "Scenario 1: sizeof(W1) must be 48");
static_assert(W2_BYTES == 24U, "Scenario 1: sizeof(W2) must be 24");
static_assert(MODEL_WEIGHTS_BYTES == 112U, "Scenario 1: sizeof(ModelWeights) mismatch");
static_assert(FEATURE_ALIGN_BYTES >= 4U, "Scenario 1: alignof(FeatureVector) >= 4");

// Scenario 2 & 3: Compile-time verification of Round-Half-Away-From-Zero.
static_assert(requantize_round(63, 7U) == 0, "Scenario 2: positive half down");
static_assert(requantize_round(64, 7U) == 1, "Scenario 2: positive half away");
static_assert(requantize_round(-63, 7U) == 0, "Scenario 3: negative half down");
static_assert(requantize_round(-64, 7U) == -1, "Scenario 3: negative half away");

// Scenario 4 & 5: Compile-time verification of ReLU and clamping.
static_assert(clamp_relu_i8(-25) == 0, "Scenario 4: ReLU negative");
static_assert(clamp_relu_i8(0) == 0, "Scenario 4: ReLU zero");
static_assert(clamp_relu_i8(50) == 50, "Scenario 4: ReLU in range");
static_assert(clamp_relu_i8(180) == 127, "Scenario 4: ReLU upper clamp");

static_assert(clamp_i8(-200) == -128, "Scenario 5: symmetric lower clamp");
static_assert(clamp_i8(-128) == -128, "Scenario 5: symmetric min bound");
static_assert(clamp_i8(127) == 127, "Scenario 5: symmetric max bound");
static_assert(clamp_i8(210) == 127, "Scenario 5: symmetric upper clamp");

// Scenarios 6..9: Golden Vectors verified at compile time too.
constexpr InferenceResult k_gv0 = run_inference(GV_NORMAL.input);
constexpr InferenceResult k_gv1 = run_inference(GV_ANOMALY_1.input);
constexpr InferenceResult k_gv2 = run_inference(GV_ANOMALY_2.input);
constexpr InferenceResult k_gv3 = run_inference(GV_NOISE.input);

static_assert(k_gv0.predicted == MotorClass::Normal && !k_gv0.alert_active, "GV0 mismatch");
static_assert(k_gv1.predicted == MotorClass::Anomaly_1 && k_gv1.alert_active, "GV1 mismatch");
static_assert(k_gv2.predicted == MotorClass::Anomaly_2 && k_gv2.alert_active, "GV2 mismatch");
static_assert(k_gv3.predicted == MotorClass::Noise && !k_gv3.alert_active, "GV3 mismatch");

void verify_result_matches(const InferenceResult& actual, const GoldenVector& expected) {
    for (size_t i = 0U; i < OUTPUT_SIZE; ++i) {
        assert(actual.logits[i] == expected.expected_logits[i]);
    }
    assert(actual.predicted == expected.expected_class);
    assert(actual.alert_active == expected.expected_alert);
}

} // namespace

namespace hal {

void gpio_set_output(uint8_t pin) {
    assert(pin < 16U);
    g_pin_output[pin] = true;
}

void gpio_write(uint8_t pin, bool level) {
    assert(pin < 16U);
    assert(g_pin_output[pin]);
    g_pin_state[pin] = level;
}

bool read_feature_vector(FeatureVector& out) {
    if (g_rx_head < g_rx_tail) {
        out = g_rx_queue[g_rx_head++];
        return true;
    }
    return false;
}

} // namespace hal

int main() {
    // Scenario 1: Memory budget & alignment in runtime assertions as well.
    assert(sizeof(k_model_weights.w1) == 48U);
    assert(sizeof(k_model_weights.w2) == 24U);
    assert(sizeof(ModelWeights) == 112U);
    assert(alignof(FeatureVector) >= 4U);

    // Scenario 2: Positive Round-Half-Away-From-Zero.
    assert(requantize_round(63, 7U) == 0);
    assert(requantize_round(64, 7U) == 1);

    // Scenario 3: Negative Round-Half-Away-From-Zero.
    assert(requantize_round(-63, 7U) == 0);
    assert(requantize_round(-64, 7U) == -1);

    // Scenario 4: Layer 1 ReLU + saturation.
    assert(clamp_relu_i8(-25) == 0);
    assert(clamp_relu_i8(0) == 0);
    assert(clamp_relu_i8(50) == 50);
    assert(clamp_relu_i8(180) == 127);

    // Scenario 5: Layer 2 symmetric clamping.
    assert(clamp_i8(-200) == -128);
    assert(clamp_i8(-128) == -128);
    assert(clamp_i8(127) == 127);
    assert(clamp_i8(210) == 127);

    // Scenarios 6..9: Golden Vectors (direct inference + HAL loop/GPIO verification).
    reset_sim();
    assert(g_pin_output[PIN_CLASS_BIT0]);
    assert(g_pin_output[PIN_CLASS_BIT1]);
    assert(g_pin_output[PIN_ALERT_LED]);

    for (size_t g = 0U; g < OUTPUT_SIZE; ++g) {
        const GoldenVector& gv = k_golden_vectors[g];
        const InferenceResult direct = run_inference(gv.input);
        verify_result_matches(direct, gv);

        push_feature(gv.input);
        loop();
        verify_result_matches(g_last_result, gv);

        const uint8_t cls_bits = static_cast<uint8_t>(gv.expected_class);
        assert(g_pin_state[PIN_CLASS_BIT0] == ((cls_bits & 0x01U) != 0U));
        assert(g_pin_state[PIN_CLASS_BIT1] == ((cls_bits & 0x02U) != 0U));
        assert(g_pin_state[PIN_ALERT_LED] == gv.expected_alert);
    }

    // Scenario 10: Input extremes (-128 and +127 across all 8 bands), no int32_t overflow.
    const FeatureVector min_extreme = {{-128, -128, -128, -128, -128, -128, -128, -128}};
    const FeatureVector max_extreme = {{127, 127, 127, 127, 127, 127, 127, 127}};

    const InferenceResult min_res = run_inference(min_extreme);
    const int8_t expected_min[OUTPUT_SIZE] = {-20, -30, -30, 109};
    for (size_t i = 0U; i < OUTPUT_SIZE; ++i) {
        assert(min_res.logits[i] == expected_min[i]);
    }
    assert(min_res.predicted == MotorClass::Noise);
    assert(!min_res.alert_active);

    const InferenceResult max_res = run_inference(max_extreme);
    const int8_t expected_max[OUTPUT_SIZE] = {-30, 73, 54, -128};
    for (size_t i = 0U; i < OUTPUT_SIZE; ++i) {
        assert(max_res.logits[i] == expected_max[i]);
    }
    assert(max_res.predicted == MotorClass::Anomaly_1);
    assert(max_res.alert_active);

    // Scenario 11: Deterministic argmax tie-breaking (strict >, lowest index wins).
    const int8_t tie_logits_0[OUTPUT_SIZE] = {40, 40, 10, -5};
    assert(classify_motor(tie_logits_0) == MotorClass::Normal);

    const int8_t tie_logits_1[OUTPUT_SIZE] = {-10, 20, 20, 5};
    assert(classify_motor(tie_logits_1) == MotorClass::Anomaly_1);

    return 0;
}
