/**
 * @file cpp-018-modbus-tcp-cell.cpp
 * @brief Platform-agnostic PLC-MCU hybrid pharmaceutical cell over Modbus TCP (CPP-018).
 *
 * Demonstrates nested C++17 namespaces, explicit :: qualification across
 * modules, selective using declarations scoped to implementation functions,
 * header include guards, MBAP Transaction ID validation, link-loss detection,
 * non-blocking reconnect, and post-reconnect synchronization reads.
 */

#include <cstdint>

#include "core/config.hpp"
#include "core/register_map.hpp"
#include "core/modbus_tcp.hpp"
#include "core/cell_controller.hpp"

// -----------------------------------------------------------------------------
// Platform-Agnostic Hardware Abstraction Layer (HAL)
// -----------------------------------------------------------------------------
namespace hal {

bool     tcp_connect(const uint8_t ip[4], uint16_t port);
void     tcp_disconnect();
bool     tcp_is_connected();
bool     tcp_send(const uint8_t* data, uint8_t len);
uint8_t  tcp_recv(uint8_t* out_buf, uint8_t max_len);

bool     gpio_read(uint8_t pin);
void     gpio_write(uint8_t pin, bool level);
void     gpio_set_input_pullup(uint8_t pin);
void     gpio_set_output(uint8_t pin);
uint32_t uptime_ms();

} // namespace hal

// -----------------------------------------------------------------------------
// Cell Supervisor Application
// -----------------------------------------------------------------------------
namespace cell::app {

constexpr uint8_t PIN_LINK_CARRIER    = 0U; // Optional carrier/link-ready input (LOW = ready)
constexpr uint8_t PIN_RUN_SWITCH      = 1U; // Operator run switch (INPUT_PULLUP, LOW = run)
constexpr uint8_t PIN_RESET_PB        = 2U; // Fault reset pushbutton (INPUT_PULLUP, LOW = pressed)

constexpr uint8_t PIN_CELL_RUN_LIGHT  = 3U; // PLC running indicator
constexpr uint8_t PIN_LINK_LOSS_ALARM = 4U; // Modbus TCP link-loss alarm
constexpr uint8_t PIN_SYNC_OK_LIGHT   = 5U; // Online & synchronized indicator
constexpr uint8_t PIN_PLC_FAULT_LIGHT = 6U; // PLC emergency or fault indicator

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
        PIN_LINK_CARRIER,
        PIN_RUN_SWITCH,
        PIN_RESET_PB,
    };
    constexpr uint8_t output_pins[] = {
        PIN_CELL_RUN_LIGHT,
        PIN_LINK_LOSS_ALARM,
        PIN_SYNC_OK_LIGHT,
        PIN_PLC_FAULT_LIGHT,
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
    g_reset_prev = !hal::gpio_read(PIN_RESET_PB);
    g_cell.set_recipe({
        !hal::gpio_read(PIN_RUN_SWITCH),
        false,
        cell::config::DEFAULT_DOSE_MG,
        cell::config::DEFAULT_BATCH_TARGET
    });
}

static void cell_step() {
    using cell::ctrl::LinkState;
    using cell::ctrl::PlcTelemetry;

    const uint32_t now_ms = hal::uptime_ms();
    const bool run_cmd = !hal::gpio_read(PIN_RUN_SWITCH);
    const bool reset_now = !hal::gpio_read(PIN_RESET_PB);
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
    hal::gpio_write(PIN_CELL_RUN_LIGHT, online && telem.valid && telem.plc_running);
    hal::gpio_write(PIN_LINK_LOSS_ALARM, g_cell.link_loss_alarm());
    hal::gpio_write(PIN_SYNC_OK_LIGHT, online);
    hal::gpio_write(
        PIN_PLC_FAULT_LIGHT,
        online && telem.valid && (telem.emergency_active || telem.plc_fault)
    );
}

} // namespace cell::app

void setup() {
    cell::app::cell_init();
}

void loop() {
    cell::app::cell_step();
}
