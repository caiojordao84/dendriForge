/**
 * @file cpp-018-arduino-modbus-tcp-cell.cpp
 * @brief Arduino Uno variant of the CPP-018 PLC-MCU hybrid Modbus TCP cell.
 *
 * Links the modular headers/sources (config.hpp, register_map.hpp,
 * modbus_tcp.hpp/.cpp, cell_controller.hpp/.cpp) using Serial (9600 bps, 8N1)
 * as a deterministic MBAP+PDU byte stream and D2..D4 / D8..D11 for GPIO.
 */

#include <Arduino.h>
#include <stdint.h>

#include "config.hpp"
#include "register_map.hpp"
#include "modbus_tcp.hpp"
#include "cell_controller.hpp"

namespace cell::pins {

constexpr uint8_t PIN_LINK_CARRIER    = 2U;  // D2 (PD2), INPUT_PULLUP (LOW = carrier up)
constexpr uint8_t PIN_RUN_SWITCH      = 3U;  // D3 (PD3), INPUT_PULLUP (LOW = run)
constexpr uint8_t PIN_RESET_PB        = 4U;  // D4 (PD4), INPUT_PULLUP (LOW = pressed)

constexpr uint8_t PIN_CELL_RUN_LIGHT  = 8U;  // D8 (PB0)
constexpr uint8_t PIN_LINK_LOSS_ALARM = 9U;  // D9 (PB1)
constexpr uint8_t PIN_SYNC_OK_LIGHT   = 10U; // D10 (PB2)
constexpr uint8_t PIN_PLC_FAULT_LIGHT = 11U; // D11 (PB3)

} // namespace cell::pins

// -----------------------------------------------------------------------------
// Arduino Hardware Abstraction Layer (HAL)
// -----------------------------------------------------------------------------
namespace hal {

static bool g_tcp_session_open = false;

bool tcp_connect(const uint8_t /*ip*/[4], uint16_t /*port*/) {
    if (digitalRead(cell::pins::PIN_LINK_CARRIER) != LOW) {
        g_tcp_session_open = false;
        return false;
    }
    while (Serial.available() > 0) {
        (void)Serial.read();
    }
    g_tcp_session_open = true;
    return true;
}

void tcp_disconnect() {
    g_tcp_session_open = false;
}

bool tcp_is_connected() {
    return g_tcp_session_open && (digitalRead(cell::pins::PIN_LINK_CARRIER) == LOW);
}

bool tcp_send(const uint8_t* data, uint8_t len) {
    if (!tcp_is_connected()) {
        return false;
    }
    return Serial.write(data, len) == len;
}

uint8_t tcp_recv(uint8_t* out_buf, uint8_t max_len) {
    uint8_t count = 0U;
    while (count < max_len && Serial.available() > 0) {
        const int value = Serial.read();
        if (value < 0) {
            break;
        }
        out_buf[count++] = static_cast<uint8_t>(value);
    }
    return count;
}

bool gpio_read(uint8_t pin) { return digitalRead(pin) == HIGH; }
void gpio_write(uint8_t pin, bool level) { digitalWrite(pin, level ? HIGH : LOW); }
void gpio_set_input_pullup(uint8_t pin) { pinMode(pin, INPUT_PULLUP); }
void gpio_set_output(uint8_t pin) { pinMode(pin, OUTPUT); }
uint32_t uptime_ms() { return millis(); }

} // namespace hal

// -----------------------------------------------------------------------------
// Cell Supervisor Application
// -----------------------------------------------------------------------------
namespace cell::app {

static cell::ctrl::CellController g_cell;
static bool g_reset_prev = false;

static const cell::ctrl::TransportOps k_transport = {
    hal::tcp_connect,
    hal::tcp_disconnect,
    hal::tcp_is_connected,
    hal::tcp_send,
    hal::tcp_recv
};

static void cell_init() {
    constexpr uint8_t input_pins[] = {
        cell::pins::PIN_LINK_CARRIER,
        cell::pins::PIN_RUN_SWITCH,
        cell::pins::PIN_RESET_PB,
    };
    constexpr uint8_t output_pins[] = {
        cell::pins::PIN_CELL_RUN_LIGHT,
        cell::pins::PIN_LINK_LOSS_ALARM,
        cell::pins::PIN_SYNC_OK_LIGHT,
        cell::pins::PIN_PLC_FAULT_LIGHT,
    };

    for (const uint8_t pin : output_pins) {
        hal::gpio_write(pin, false);
        hal::gpio_set_output(pin);
    }
    for (const uint8_t pin : input_pins) {
        hal::gpio_set_input_pullup(pin);
    }

    const uint32_t now_ms = hal::uptime_ms();
    g_cell.init(now_ms);
    g_reset_prev = !hal::gpio_read(cell::pins::PIN_RESET_PB);
    g_cell.set_recipe({
        !hal::gpio_read(cell::pins::PIN_RUN_SWITCH),
        false,
        cell::config::DEFAULT_DOSE_MG,
        cell::config::DEFAULT_BATCH_TARGET
    });
}

static void cell_step() {
    using cell::ctrl::LinkState;
    using cell::ctrl::PlcTelemetry;

    const uint32_t now_ms = hal::uptime_ms();
    const bool run_cmd = !hal::gpio_read(cell::pins::PIN_RUN_SWITCH);
    const bool reset_now = !hal::gpio_read(cell::pins::PIN_RESET_PB);
    const bool reset_edge = reset_now && !g_reset_prev;
    g_reset_prev = reset_now;

    g_cell.set_recipe({
        run_cmd,
        reset_edge,
        cell::config::DEFAULT_DOSE_MG,
        cell::config::DEFAULT_BATCH_TARGET
    });
    g_cell.step(now_ms, k_transport);

    const PlcTelemetry& telem = g_cell.telemetry();
    const bool online = (g_cell.link_state() == LinkState::Online);
    hal::gpio_write(cell::pins::PIN_CELL_RUN_LIGHT, online && telem.valid && telem.plc_running);
    hal::gpio_write(cell::pins::PIN_LINK_LOSS_ALARM, g_cell.link_loss_alarm());
    hal::gpio_write(cell::pins::PIN_SYNC_OK_LIGHT, online);
    hal::gpio_write(
        cell::pins::PIN_PLC_FAULT_LIGHT,
        online && telem.valid && (telem.emergency_active || telem.plc_fault)
    );
}

} // namespace cell::app

void setup() {
    Serial.begin(9600UL);
    cell::app::cell_init();
}

void loop() {
    cell::app::cell_step();
}
