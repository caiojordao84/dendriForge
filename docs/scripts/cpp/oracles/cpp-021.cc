#include "../CPP-021/cpp-021-embedded-webserver.cpp"

#include <cassert>
#include <cmath>
#include <cstdint>
#include <string>

namespace {

float g_temp_c = 24.5f;
float g_pres_bar = 3.2f;
bool g_ext_fault = false;
bool g_pump_out = false;
bool g_lockout_led = false;
uint32_t g_clock_ms = 1000UL;

void reset_sim() {
    g_temp_c = 24.5f;
    g_pres_bar = 3.2f;
    g_ext_fault = false;
    g_pump_out = false;
    g_lockout_led = false;
    g_clock_ms = 1000UL;
    setup();
    loop();
}

std::string find_header(const app::HttpResponse& resp, const std::string& name) {
    for (const app::HttpHeader& hdr : resp.headers) {
        if (hdr.name == name) {
            return hdr.value;
        }
    }
    return std::string();
}

void assert_standard_headers(const app::HttpResponse& resp, uint16_t expected_status) {
    assert(resp.status_code == expected_status);
    assert(find_header(resp, "Content-Type") == "application/json");
    assert(find_header(resp, "Cache-Control") == "no-store");
    assert(find_header(resp, "Content-Length") == std::to_string(resp.body.size()));
}

app::HttpResponse call_api(app::HttpMethod method,
                           const std::string& path,
                           const std::string& body = "") {
    app::HttpRequest req;
    req.method = method;
    req.path = path;
    req.body = body;
    return app::handle_request(req);
}

} // namespace

float hal::read_temperature_c() { return g_temp_c; }
float hal::read_pressure_bar() { return g_pres_bar; }
bool hal::read_external_fault() { return g_ext_fault; }
void hal::write_pump_output(bool on) { g_pump_out = on; }
void hal::write_lockout_led(bool on) { g_lockout_led = on; }
uint32_t hal::uptime_ms() { return g_clock_ms; }

static void check_initial_and_telemetry_get() {
    reset_sim();
    assert(app::g_state.pump_enabled == false);
    assert(std::fabs(app::g_state.setpoint_c - 25.0f) < 1e-4f);
    assert(app::g_state.safety_lockout == false);
    assert(app::g_state.request_count == 0UL);
    assert(g_pump_out == false && g_lockout_led == false);

    g_clock_ms = 2500UL;
    const app::HttpResponse resp = call_api(app::HttpMethod::Get, "/api/telemetry");
    assert_standard_headers(resp, 200U);
    assert(resp.body ==
           "{\"temperature_c\":24.5,\"pressure_bar\":3.2,\"setpoint_c\":25.0,"
           "\"pump_enabled\":false,\"safety_lockout\":false,\"uptime_ms\":2500,"
           "\"request_count\":1}");
}

static void check_setpoint_validation_and_bounds() {
    reset_sim();

    // Valid setpoint updates including boundaries 15.0 and 60.0.
    app::HttpResponse resp = call_api(app::HttpMethod::Post, "/api/setpoint", " 32.5\r\n");
    assert_standard_headers(resp, 200U);
    assert(resp.body == "{\"setpoint_c\":32.5}");
    assert(std::fabs(app::g_state.setpoint_c - 32.5f) < 1e-4f);

    // Invalid inputs must return 400 Bad Request and leave setpoint_c = 32.5 untouched.
    const char* bad_bodies[] = {"", "   ", "abc", "32.5abc", "14.9", "60.1", "nan", "inf"};
    uint32_t expected_reqs = 1UL;
    for (const char* bad : bad_bodies) {
        resp = call_api(app::HttpMethod::Post, "/api/setpoint", bad);
        ++expected_reqs;
        assert_standard_headers(resp, 400U);
        assert(resp.body == "{\"error\":\"invalid_setpoint\"}");
        assert(std::fabs(app::g_state.setpoint_c - 32.5f) < 1e-4f);
        assert(app::g_state.request_count == expected_reqs);
    }

    assert_standard_headers(call_api(app::HttpMethod::Post, "/api/setpoint", "15.0"), 200U);
    assert(std::fabs(app::g_state.setpoint_c - 15.0f) < 1e-4f);
    assert_standard_headers(call_api(app::HttpMethod::Post, "/api/setpoint", "60.0"), 200U);
    assert(std::fabs(app::g_state.setpoint_c - 60.0f) < 1e-4f);
}

static void check_pump_and_safety_lockout() {
    reset_sim();

    // Invalid pump payloads return 400 and leave pump_enabled = false.
    app::HttpResponse resp = call_api(app::HttpMethod::Post, "/api/pump", "");
    assert_standard_headers(resp, 400U);
    assert(app::g_state.pump_enabled == false && g_pump_out == false);

    resp = call_api(app::HttpMethod::Post, "/api/pump", "toggle");
    assert_standard_headers(resp, 400U);
    assert(app::g_state.pump_enabled == false && g_pump_out == false);

    // Valid on / off / state=on / state=off.
    resp = call_api(app::HttpMethod::Post, "/api/pump", "on");
    assert_standard_headers(resp, 200U);
    assert(resp.body == "{\"pump_enabled\":true}");
    assert(app::g_state.pump_enabled == true && g_pump_out == true);

    resp = call_api(app::HttpMethod::Post, "/api/pump", "state=off");
    assert_standard_headers(resp, 200U);
    assert(resp.body == "{\"pump_enabled\":false}");
    assert(app::g_state.pump_enabled == false && g_pump_out == false);

    resp = call_api(app::HttpMethod::Post, "/api/pump", "state=on\n");
    assert_standard_headers(resp, 200U);
    assert(app::g_state.pump_enabled == true && g_pump_out == true);

    // Over-temperature >= 85.0 C triggers safety_lockout and cuts pump output.
    g_temp_c = 85.0f;
    loop();
    assert(app::g_state.safety_lockout == true);
    assert(app::g_state.pump_enabled == false && g_pump_out == false && g_lockout_led == true);

    // Turning pump on during lockout returns 409 Conflict; turning off returns 200 OK.
    resp = call_api(app::HttpMethod::Post, "/api/pump", "on");
    assert_standard_headers(resp, 409U);
    assert(resp.body == "{\"error\":\"safety_lockout_active\"}");
    assert(app::g_state.pump_enabled == false && g_pump_out == false);

    resp = call_api(app::HttpMethod::Post, "/api/pump", "off");
    assert_standard_headers(resp, 200U);
    assert(resp.body == "{\"pump_enabled\":false}");

    // Reset with fault still active returns 409 Conflict; non-empty body returns 400.
    resp = call_api(app::HttpMethod::Post, "/api/reset", "force");
    assert_standard_headers(resp, 400U);
    resp = call_api(app::HttpMethod::Post, "/api/reset", "");
    assert_standard_headers(resp, 409U);
    assert(resp.body == "{\"error\":\"fault_condition_active\"}");
    assert(app::g_state.safety_lockout == true);

    // Cool down below 85.0 C -> Reset succeeds with 200 OK and keeps pump_enabled = false.
    g_temp_c = 42.0f;
    resp = call_api(app::HttpMethod::Post, "/api/reset", "");
    assert_standard_headers(resp, 200U);
    assert(resp.body == "{\"safety_lockout\":false,\"pump_enabled\":false}");
    assert(app::g_state.safety_lockout == false && app::g_state.pump_enabled == false);
    assert(g_lockout_led == false && g_pump_out == false);

    // External fault also locks out pump until cleared + reset.
    g_ext_fault = true;
    resp = call_api(app::HttpMethod::Post, "/api/pump", "on");
    assert_standard_headers(resp, 409U);
    g_ext_fault = false;
    resp = call_api(app::HttpMethod::Post, "/api/reset", "");
    assert_standard_headers(resp, 200U);
    resp = call_api(app::HttpMethod::Post, "/api/pump", "on");
    assert_standard_headers(resp, 200U);
    assert(g_pump_out == true);
}

static void check_404_405_and_raw_http() {
    reset_sim();

    // 404 Not Found
    app::HttpResponse resp = call_api(app::HttpMethod::Get, "/api/unknown");
    assert_standard_headers(resp, 404U);
    assert(resp.body == "{\"error\":\"not_found\"}");
    assert(app::g_state.request_count == 1UL);

    // 405 Method Not Allowed with Allow header
    resp = call_api(app::HttpMethod::Get, "/api/pump");
    assert_standard_headers(resp, 405U);
    assert(find_header(resp, "Allow") == "POST");
    assert(resp.body == "{\"error\":\"method_not_allowed\"}");

    resp = call_api(app::HttpMethod::Post, "/api/telemetry");
    assert_standard_headers(resp, 405U);
    assert(find_header(resp, "Allow") == "GET");
    assert(resp.body == "{\"error\":\"method_not_allowed\"}");
    assert(app::g_state.request_count == 3UL);

    // End-to-end raw HTTP/1.1 serialization and request_count tracking.
    const std::string raw_post =
        "POST /api/setpoint HTTP/1.1\r\n"
        "Host: 192.168.1.50\r\n"
        "Content-Length: 4\r\n"
        "\r\n"
        "37.5";
    const std::string raw_reply = app::handle_raw_http(raw_post);
    assert(raw_reply.find("HTTP/1.1 200 OK\r\n") == 0U);
    assert(raw_reply.find("Content-Type: application/json\r\n") != std::string::npos);
    assert(raw_reply.find("Cache-Control: no-store\r\n") != std::string::npos);
    assert(raw_reply.find("Content-Length: 19\r\n") != std::string::npos);
    assert(raw_reply.find("\r\n\r\n{\"setpoint_c\":37.5}") != std::string::npos);
    assert(app::g_state.request_count == 4UL);

    const std::string raw_bad = app::handle_raw_http("BAD_REQUEST_LINE");
    assert(raw_bad.find("HTTP/1.1 400 Bad Request\r\n") == 0U);
    assert(app::g_state.request_count == 5UL);
}

int main() {
    check_initial_and_telemetry_get();
    check_setpoint_validation_and_bounds();
    check_pump_and_safety_lockout();
    check_404_405_and_raw_http();
    return 0;
}
