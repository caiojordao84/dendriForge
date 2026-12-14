#include "../CPP-004/cpp-004-cyclic-hardware-timers.cpp"

#include <cassert>
static bool levels[13];
static unsigned ms;
static bool interrupts = true;
void hal::hw_timer_init(uint32_t reload_ticks) {
    assert(reload_ticks == 249);
}
bool hal::irq_disable() {
    const bool was_enabled = interrupts;
    interrupts = false;
    return was_enabled;
}
void hal::irq_restore(bool was_enabled) {
    assert(!interrupts);
    interrupts = was_enabled;
}
bool hal::gpio_read(uint8_t pin) {
    assert(pin == 4);
    return ms >= 10 && ms < 500;
}
void hal::gpio_write(uint8_t pin, bool level) {
    assert(pin >= 10 && pin <= 12);
    levels[pin] = level;
}
int main() {
    setup();
    for (ms = 1; ms < 920; ++ms) {
        isr::hw_timer_isr();
        loop();
        assert(levels[10] == (ms >= 310 && ms < 500));
        assert(levels[11] == (ms >= 10 && ms < 900));
        assert(levels[12] == (ms >= 10 && ms < 260));
    }
    assert(app::g_diag.ton_fire_latency_ms == 0 && interrupts);

    plc::TP tp{250, 0, 0, false, false, false};
    tp.update(true, 10);
    tp.update(false, 50);
    tp.update(false, 259);
    assert(tp.q && tp.et_ms == 249);
    tp.update(false, 260);
    assert(!tp.q && tp.et_ms == 0);
    tp.update(true, 261);
    tp.update(true, 511);
    assert(!tp.q && tp.et_ms == 250);
    tp.update(false, 512);
    assert(tp.et_ms == 0);

    plc::TON ton{300, 0, 0, false, false};
    ton.update(true, 100);
    ton.update(true, 400);
    ton.update(true, 99);  // Nearly one full 32-bit clock period later.
    ton.update(true, 100);
    assert(ton.q && ton.et_ms == 300);
    ton.update(false, 101);
    assert(!ton.q && ton.et_ms == 0);

    plc::TOF tof{400, 0, 0, false, false, false};
    tof.update(true, 10);
    tof.update(false, 20);
    tof.update(false, 419);
    assert(tof.q && tof.et_ms == 399);
    tof.update(true, 420);
    assert(tof.q && tof.et_ms == 0);

    interrupts = false;
    isr::hw_timer_isr();
    isr::hw_timer_isr();
    bool pending = false;
    assert(isr::read_tick_atomic(pending) == 921 && pending);
    assert(isr::g_isr_overruns == 1 && !interrupts);
}
