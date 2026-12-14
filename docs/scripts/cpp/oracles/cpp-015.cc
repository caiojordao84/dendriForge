#include "../CPP-015/cpp-015-pneumatic-station.cpp"

#include <cassert>
#include <limits>

enum Coil : uint8_t { A_EXT = 1U, A_RET = 2U, B_EXT = 4U, B_RET = 8U };
enum Limit : uint8_t { A0 = 1U, A1 = 2U, B0 = 4U, B1 = 8U };

static uint32_t clock_ms;
static bool input_high[12];
static bool pullup_configured[12];
static bool output_high[7];
static bool output_configured[7];

static uint8_t coil_mask() {
    uint8_t mask = 0U;
    for (uint8_t bit = 0U; bit < 4U; ++bit) {
        if (output_high[bit]) mask |= static_cast<uint8_t>(1U << bit);
    }
    return mask;
}

bool hal::gpio_read(uint8_t pin) {
    assert(pin < 12U && pullup_configured[pin]);
    return input_high[pin];
}

void hal::gpio_write(uint8_t pin, bool level) {
    assert(pin >= 12U && pin <= 18U);
    assert(output_configured[pin - 12U] || !level);
    output_high[pin - 12U] = level;
    // Inspect each write, including the transient between opposing commands.
    switch (coil_mask()) {
        case 0U: case A_EXT: case A_RET: case B_EXT: case B_RET:
        case A_EXT | B_EXT: case A_RET | B_RET:
            break;
        default:
            assert(false && "coil commands overlapped");
    }
}

void hal::gpio_set_input_pullup(uint8_t pin) {
    assert(pin < 12U);
    pullup_configured[pin] = true;
}

void hal::gpio_set_output(uint8_t pin) {
    assert(pin >= 12U && pin <= 18U && !output_high[pin - 12U]);
    output_configured[pin - 12U] = true;
}

uint32_t hal::uptime_ms() { return clock_ms; }

static void limits(uint8_t active) {
    for (uint8_t bit = 0U; bit < 4U; ++bit) {
        input_high[bit] = (active & (1U << bit)) == 0U;
    }
}

static void selector(uint8_t mode) {
    for (uint8_t bit = 0U; bit < 4U; ++bit) {
        input_high[4U + bit] = (mode & (1U << bit)) == 0U;
    }
}

static void start(bool pressed) { input_high[9] = !pressed; }
static void stop(bool pressed) { input_high[10] = pressed; }
static void emergency(bool pressed) { input_high[8] = pressed; }
static void reset(bool pressed) { input_high[11] = !pressed; }

static void scan_after(uint32_t elapsed_ms) {
    clock_ms += elapsed_ms;
    loop();
}

static void expect(uint8_t coils, app::FaultCode fault = app::FaultCode::None) {
    assert(coil_mask() == coils);
    assert(output_high[4] == (coils != 0U));
    assert(output_high[5] == (fault != app::FaultCode::None && fault != app::FaultCode::Timeout));
    assert(output_high[6] == (fault == app::FaultCode::Timeout));
    assert(app::g_station.fault_reason == fault);
}

static void prepare(uint8_t mode = 0U, bool start_held = false, uint32_t now_ms = 0U) {
    for (bool& configured : pullup_configured) configured = false;
    for (bool& configured : output_configured) configured = false;
    clock_ms = now_ms;
    limits(A0 | B0);
    selector(mode);
    start(start_held);
    stop(false);
    emergency(false);
    reset(false);
    setup();
    scan_after(0U);
    expect(0U);
}

static void check_start_interlocks() {
    prepare(0U, true);
    scan_after(100U);
    expect(0U); // Start held during setup
    start(false);
    limits(B0);
    scan_after(1U);
    start(true);
    scan_after(1U);
    expect(0U); // Start outside Home
    limits(A0 | B0);
    scan_after(1U);
    expect(0U); // Arriving Home does not reuse the previous press
    start(false);
    stop(true);
    scan_after(1U);
    start(true);
    scan_after(1U);
    expect(0U); // Stop contact open
    stop(false);
    scan_after(1U);
    expect(0U);
    start(false);
    scan_after(1U);
    start(true);
    scan_after(1U);
    expect(A_EXT);
}

struct ExpectedStep {
    uint8_t coils;
    uint8_t end_limits;
    uint8_t partial_limits; // zero for a single-cylinder step
};

template <unsigned N>
static void check_sequence(uint8_t mode, const ExpectedStep (&steps)[N]) {
    prepare(mode);
    start(true);
    scan_after(0U);
    expect(steps[0].coils);
    selector(15U); // The selector is ignored through the last step.
    for (unsigned index = 0U; index < N; ++index) {
        const ExpectedStep& step = steps[index];
        if (step.partial_limits != 0U) {
            limits(step.partial_limits);
            scan_after(100U);
            scan_after(600U);
            expect(step.coils); // One of the two targets does not start dwell.
        }
        limits(step.end_limits);
        scan_after(50U);
        scan_after(499U);
        expect(step.coils);
        scan_after(1U);
        expect(index + 1U < N ? steps[index + 1U].coils : 0U);
    }
    scan_after(100U);
    expect(0U); // A held Start does not repeat the cycle.
    start(false);
    scan_after(1U);
    start(true);
    scan_after(1U);
    expect(0U, app::FaultCode::InvalidMode); // The next press uses the new selector.
}

static void check_timing() {
    prepare();
    start(true);
    scan_after(0U);
    scan_after(2999U);
    expect(A_EXT);
    scan_after(1U);
    expect(0U, app::FaultCode::Timeout);

    prepare();
    start(true);
    scan_after(0U);
    limits(A1 | B0);
    scan_after(3001U);
    expect(0U, app::FaultCode::Timeout); // First observation beyond the deadline.

    prepare(0U, false, std::numeric_limits<uint32_t>::max() - 1500U);
    start(true);
    scan_after(0U);
    limits(A1 | B0);
    scan_after(3000U);
    expect(A_EXT); // Confirmation at the deadline, across wraparound.
    scan_after(499U);
    expect(A_EXT);
    scan_after(1U);
    expect(B_EXT);
    scan_after(2999U); // The next movement has its own full timeout.
    expect(B_EXT);
    scan_after(1U);
    expect(0U, app::FaultCode::Timeout);

    prepare(1U);
    start(true);
    scan_after(0U);
    limits(A1 | B1);
    scan_after(50U);
    limits(A1);
    scan_after(490U);
    expect(A_EXT | B_EXT);
    limits(A1 | B1);
    scan_after(10U);
    scan_after(499U);
    expect(A_EXT | B_EXT); // Losing either confirmation restarts dwell.
    scan_after(1U);
    expect(A_RET);

    prepare();
    start(true);
    scan_after(0U);
    limits(A1 | B0);
    scan_after(2900U);
    limits(B0);
    scan_after(100U);
    expect(0U, app::FaultCode::Timeout);
}

static void check_stop_and_faults() {
    prepare();
    start(true);
    scan_after(0U);
    limits(A1 | B0);
    scan_after(100U);
    scan_after(500U);
    expect(B_EXT);
    stop(true);
    scan_after(1U);
    expect(0U);
    assert(app::g_station.state == app::MachineState::Idle);
    stop(false);
    limits(A0 | B0);
    scan_after(1U);
    expect(0U);

    start(false);
    scan_after(1U);
    start(true);
    scan_after(1U);
    expect(A_EXT);
    limits(A0 | A1 | B0);
    scan_after(1U);
    expect(0U, app::FaultCode::SensorConflict);

    emergency(true);
    reset(true);
    scan_after(1U);
    expect(0U, app::FaultCode::Emergency); // Emergency takes priority over conflict and Reset.
    emergency(false);
    scan_after(1U);
    expect(0U, app::FaultCode::Emergency); // Keep the latched reason.
    limits(B0); // A is neither fully extended nor fully retracted.
    scan_after(1U);
    expect(0U, app::FaultCode::Emergency); // A rejected Reset must be pressed again.
    reset(false);
    scan_after(1U);
    reset(true);
    scan_after(1U);
    expect(0U);
    limits(A0 | B0);
    scan_after(1U);
    expect(0U); // Reset and return Home do not restart with Start held.

    limits(A0 | B0 | B1);
    scan_after(1U);
    expect(0U, app::FaultCode::SensorConflict);
    reset(false);
    scan_after(1U);
    reset(true);
    scan_after(1U);
    expect(0U, app::FaultCode::SensorConflict); // Reset is rejected while either pair conflicts.
}

int main() {
    check_start_interlocks();
    check_sequence(0U, {{A_EXT, A1 | B0, 0U}, {B_EXT, A1 | B1, 0U},
                       {A_RET, A0 | B1, 0U}, {B_RET, A0 | B0, 0U}});
    check_sequence(1U, {{A_EXT | B_EXT, A1 | B1, A1 | B0}, {A_RET, A0 | B1, 0U},
                       {B_RET, A0 | B0, 0U}});
    check_sequence(2U, {{A_EXT, A1 | B0, 0U}, {B_EXT, A1 | B1, 0U},
                       {A_RET | B_RET, A0 | B0, A0 | B1}});
    check_sequence(3U, {{A_EXT, A1 | B0, 0U}, {A_RET, A0 | B0, 0U},
                       {B_EXT, A0 | B1, 0U}, {B_RET, A0 | B0, 0U}});
    check_timing();
    check_stop_and_faults();
}
