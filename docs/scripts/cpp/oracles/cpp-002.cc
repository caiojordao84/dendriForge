#include "../CPP-002/cpp-002-encoder-telemetry.cpp"

#include <array>
#include <cassert>
#include <cstring>
static int8_t delta;
static unsigned count;
static uint32_t clock_ms;
static bool available = true;
static std::array<uint8_t, 8> latest;
int8_t hal::encoder_read_delta() {
    return delta;
}
bool hal::telemetry_try_write(const uint8_t *frame, uint8_t length) {
    assert(length == latest.size());
    if (!available) {
        return false;
    }
    ++count;
    std::memcpy(latest.data(), frame, length);
    return true;
}
uint32_t hal::uptime_ms() {
    return clock_ms;
}
int main() {
    setup();
    loop();
    assert(count == 0);
    delta = 127;
    for (unsigned i = 0; i < 260; ++i) {
        clock_ms += 5;
        loop();
    }
    assert((latest ==
            std::array<uint8_t, 8>{0xaa, 0x05, 0, 0, 0x7f, 0xff, 0x7f, 0x50}));
    delta = -128;
    for (unsigned i = 0; i < 513; ++i) {
        clock_ms += 5;
        loop();
    }
    assert((latest == std::array<uint8_t, 8>{0xaa, 0x0b, 0xff, 0xff, 0x80, 0,
                                             0x80, 0xa1}));
    assert(count == 773);
    app::g_enc.total_pulses = UINT64_MAX - 100U;
    loop();
    assert(app::g_enc.total_pulses == UINT64_MAX);

    clock_ms = 0;
    setup();
    count = 0;
    available = false;
    delta = 1;
    for (unsigned i = 0; i < 400; ++i) {
        clock_ms = i / 10;
        loop();
    }
    assert(app::g_enc.position == 400 && count == 0);
    available = true;
    delta = 0;
    loop();
    assert(count == 1);
    assert((latest == std::array<uint8_t, 8>{0xaa, 0x01, 0x00, 0x00,
                                             0x01, 0x90, 0x01, 0x3b}));
}
