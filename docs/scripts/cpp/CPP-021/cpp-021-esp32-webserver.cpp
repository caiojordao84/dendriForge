/**
 * @file cpp-021-esp32-webserver.cpp
 * @brief ESP32 embedded HTTP telemetry REST server variant (CPP-021).
 *
 * Uses WiFiServer(80) and ESP32 GPIO/ADC peripherals with the same HttpRouter,
 * local-capturing lambdas with trailing return types (-> HttpResponse),
 * header/body HttpResponse separation, and safety lockout priority as
 * cpp-021-embedded-webserver.cpp.
 */

#include <Arduino.h>
#include <WiFi.h>

#include <cerrno>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <functional>
#include <string>
#include <vector>

namespace cfg {

constexpr uint8_t  PIN_TEMP_ADC   = 34U;
constexpr uint8_t  PIN_PRES_ADC   = 35U;
constexpr uint8_t  PIN_EXT_FAULT  = 27U; // NC/active-low external fault input
constexpr uint8_t  PIN_PUMP_OUT   = 25U;
constexpr uint8_t  PIN_LOCKOUT_LED = 26U;
constexpr uint16_t HTTP_PORT      = 80U;

} // namespace cfg

// -----------------------------------------------------------------------------
// ESP32 Hardware Abstraction Layer (HAL)
// -----------------------------------------------------------------------------
namespace hal {

float read_temperature_c() {
    const int raw = analogRead(cfg::PIN_TEMP_ADC);
    const int clamped = (raw < 0) ? 0 : ((raw > 4095) ? 4095 : raw);
    return (static_cast<float>(clamped) * 100.0f) / 4095.0f;
}

float read_pressure_bar() {
    const int raw = analogRead(cfg::PIN_PRES_ADC);
    const int clamped = (raw < 0) ? 0 : ((raw > 4095) ? 4095 : raw);
    return (static_cast<float>(clamped) * 10.0f) / 4095.0f;
}

bool read_external_fault() { return digitalRead(cfg::PIN_EXT_FAULT) == LOW; }
void write_pump_output(bool on) { digitalWrite(cfg::PIN_PUMP_OUT, on ? HIGH : LOW); }
void write_lockout_led(bool on) { digitalWrite(cfg::PIN_LOCKOUT_LED, on ? HIGH : LOW); }
uint32_t uptime_ms() { return millis(); }

} // namespace hal

// -----------------------------------------------------------------------------
// HTTP Types, Router & Telemetry Application
// -----------------------------------------------------------------------------
namespace app {

enum class HttpMethod : uint8_t {
    Unknown = 0U,
    Get,
    Post,
    Put,
    Delete
};

struct HttpHeader {
    std::string name;
    std::string value;
};

struct HttpRequest {
    HttpMethod              method;
    std::string             path;
    std::vector<HttpHeader> headers;
    std::string             body;
};

struct HttpResponse {
    uint16_t                status_code;
    std::string             reason_phrase;
    std::vector<HttpHeader> headers;
    std::string             body;
};

struct TelemetryState {
    float    temperature_c;
    float    pressure_bar;
    uint32_t uptime_ms;

    bool     pump_enabled;
    float    setpoint_c;
    bool     safety_lockout;
    bool     external_fault;
    uint32_t request_count;
};

static std::string trim_ascii(const std::string& input) {
    size_t start = 0U;
    while (start < input.size() &&
           (input[start] == ' ' || input[start] == '\t' ||
            input[start] == '\r' || input[start] == '\n')) {
        ++start;
    }
    size_t end = input.size();
    while (end > start &&
           (input[end - 1U] == ' ' || input[end - 1U] == '\t' ||
            input[end - 1U] == '\r' || input[end - 1U] == '\n')) {
        --end;
    }
    return input.substr(start, end - start);
}

static bool parse_strict_float(const std::string& raw, float& out_value) {
    const std::string trimmed = trim_ascii(raw);
    if (trimmed.empty()) {
        return false;
    }
    errno = 0;
    char* end_ptr = nullptr;
    const float parsed = std::strtof(trimmed.c_str(), &end_ptr);
    if (end_ptr == trimmed.c_str() || *end_ptr != '\0' || errno == ERANGE) {
        return false;
    }
    if (!std::isfinite(parsed)) {
        return false;
    }
    out_value = parsed;
    return true;
}

static HttpMethod parse_http_method(const std::string& token) {
    if (token == "GET")    return HttpMethod::Get;
    if (token == "POST")   return HttpMethod::Post;
    if (token == "PUT")    return HttpMethod::Put;
    if (token == "DELETE") return HttpMethod::Delete;
    return HttpMethod::Unknown;
}

static const char* method_to_str(HttpMethod method) {
    switch (method) {
        case HttpMethod::Get:    return "GET";
        case HttpMethod::Post:   return "POST";
        case HttpMethod::Put:    return "PUT";
        case HttpMethod::Delete: return "DELETE";
        case HttpMethod::Unknown:
        default:                 return "UNKNOWN";
    }
}

static HttpResponse make_json_response(uint16_t status_code,
                                       const char* reason_phrase,
                                       const std::string& body,
                                       const char* allow_header = nullptr) {
    HttpResponse resp;
    resp.status_code = status_code;
    resp.reason_phrase = reason_phrase;
    resp.body = body;
    resp.headers.push_back({"Content-Type", "application/json"});
    resp.headers.push_back({"Cache-Control", "no-store"});
    resp.headers.push_back({"Content-Length", std::to_string(resp.body.size())});
    if (allow_header != nullptr && allow_header[0] != '\0') {
        resp.headers.push_back({"Allow", allow_header});
    }
    return resp;
}

class HttpRouter {
public:
    using Handler = std::function<HttpResponse(const HttpRequest&)>;

    void clear() {
        routes_.clear();
    }

    void add_route(HttpMethod method, const std::string& path, Handler handler) {
        routes_.push_back(RouteEntry{method, path, handler});
    }

    HttpResponse dispatch(const HttpRequest& req, uint32_t& request_count) const {
        ++request_count;

        std::string allowed_methods;
        for (const RouteEntry& entry : routes_) {
            if (entry.path == req.path) {
                if (entry.method == req.method) {
                    return entry.handler(req);
                }
                if (!allowed_methods.empty()) {
                    allowed_methods += ", ";
                }
                allowed_methods += method_to_str(entry.method);
            }
        }

        if (!allowed_methods.empty()) {
            return make_json_response(
                405U,
                "Method Not Allowed",
                "{\"error\":\"method_not_allowed\"}",
                allowed_methods.c_str()
            );
        }

        return make_json_response(404U, "Not Found", "{\"error\":\"not_found\"}");
    }

private:
    struct RouteEntry {
        HttpMethod  method;
        std::string path;
        Handler     handler;
    };

    std::vector<RouteEntry> routes_;
};

static TelemetryState g_state = {};
static HttpRouter g_router;
static WiFiServer g_server(cfg::HTTP_PORT);

static void register_telemetry_routes(HttpRouter& router, TelemetryState& state) {
    const float min_sp = 15.0f;
    const float max_sp = 60.0f;
    const float lockout_temp = 85.0f;

    router.clear();

    router.add_route(
        HttpMethod::Get,
        "/api/telemetry",
        [&state](const HttpRequest& /*req*/) -> HttpResponse {
            char buf[224];
            std::snprintf(
                buf,
                sizeof(buf),
                "{\"temperature_c\":%.1f,\"pressure_bar\":%.1f,\"setpoint_c\":%.1f,"
                "\"pump_enabled\":%s,\"safety_lockout\":%s,\"uptime_ms\":%lu,"
                "\"request_count\":%lu}",
                static_cast<double>(state.temperature_c),
                static_cast<double>(state.pressure_bar),
                static_cast<double>(state.setpoint_c),
                state.pump_enabled ? "true" : "false",
                state.safety_lockout ? "true" : "false",
                static_cast<unsigned long>(state.uptime_ms),
                static_cast<unsigned long>(state.request_count)
            );
            return make_json_response(200U, "OK", std::string(buf));
        }
    );

    router.add_route(
        HttpMethod::Post,
        "/api/pump",
        [&state](const HttpRequest& req) -> HttpResponse {
            const std::string body = trim_ascii(req.body);
            bool requested_on = false;
            if (body == "on" || body == "state=on") {
                requested_on = true;
            } else if (body == "off" || body == "state=off") {
                requested_on = false;
            } else {
                return make_json_response(
                    400U, "Bad Request", "{\"error\":\"invalid_pump_state\"}"
                );
            }

            if (requested_on && state.safety_lockout) {
                state.pump_enabled = false;
                return make_json_response(
                    409U, "Conflict", "{\"error\":\"safety_lockout_active\"}"
                );
            }

            state.pump_enabled = requested_on;
            const std::string json = std::string("{\"pump_enabled\":") +
                                     (state.pump_enabled ? "true" : "false") + "}";
            return make_json_response(200U, "OK", json);
        }
    );

    router.add_route(
        HttpMethod::Post,
        "/api/setpoint",
        [&state, min_sp, max_sp](const HttpRequest& req) -> HttpResponse {
            float candidate = 0.0f;
            if (!parse_strict_float(req.body, candidate) ||
                candidate < min_sp || candidate > max_sp) {
                return make_json_response(
                    400U, "Bad Request", "{\"error\":\"invalid_setpoint\"}"
                );
            }

            state.setpoint_c = candidate;
            char buf[64];
            std::snprintf(
                buf, sizeof(buf), "{\"setpoint_c\":%.1f}", static_cast<double>(state.setpoint_c)
            );
            return make_json_response(200U, "OK", std::string(buf));
        }
    );

    router.add_route(
        HttpMethod::Post,
        "/api/reset",
        [&state, lockout_temp](const HttpRequest& req) -> HttpResponse {
            if (!trim_ascii(req.body).empty()) {
                return make_json_response(
                    400U, "Bad Request", "{\"error\":\"unexpected_body\"}"
                );
            }
            if (state.temperature_c >= lockout_temp || state.external_fault) {
                state.safety_lockout = true;
                state.pump_enabled = false;
                return make_json_response(
                    409U, "Conflict", "{\"error\":\"fault_condition_active\"}"
                );
            }

            state.safety_lockout = false;
            state.pump_enabled = false;
            return make_json_response(
                200U, "OK", "{\"safety_lockout\":false,\"pump_enabled\":false}"
            );
        }
    );
}

static void sync_telemetry_and_safety() {
    constexpr float k_lockout_temp_c = 85.0f;
    g_state.temperature_c = hal::read_temperature_c();
    g_state.pressure_bar = hal::read_pressure_bar();
    g_state.external_fault = hal::read_external_fault();
    g_state.uptime_ms = hal::uptime_ms();

    if (g_state.temperature_c >= k_lockout_temp_c || g_state.external_fault) {
        g_state.safety_lockout = true;
        g_state.pump_enabled = false;
    }
}

static void apply_hardware_outputs() {
    const bool run_pump = g_state.pump_enabled && !g_state.safety_lockout;
    hal::write_pump_output(run_pump);
    hal::write_lockout_led(g_state.safety_lockout);
}

static bool parse_http_request(const std::string& raw, HttpRequest& out) {
    out = HttpRequest{};
    size_t hdr_end = raw.find("\r\n\r\n");
    size_t sep_len = 4U;
    if (hdr_end == std::string::npos) {
        hdr_end = raw.find("\n\n");
        sep_len = 2U;
    }
    const std::string header_block =
        (hdr_end == std::string::npos) ? raw : raw.substr(0U, hdr_end);
    out.body = (hdr_end == std::string::npos) ? std::string() : raw.substr(hdr_end + sep_len);

    size_t line_end = header_block.find('\n');
    const std::string request_line = trim_ascii(
        (line_end == std::string::npos) ? header_block : header_block.substr(0U, line_end)
    );
    const size_t sp1 = request_line.find(' ');
    if (sp1 == std::string::npos) {
        return false;
    }
    const size_t sp2 = request_line.find(' ', sp1 + 1U);
    const std::string method_tok = request_line.substr(0U, sp1);
    const std::string path_tok =
        (sp2 == std::string::npos)
            ? request_line.substr(sp1 + 1U)
            : request_line.substr(sp1 + 1U, sp2 - sp1 - 1U);

    out.method = parse_http_method(method_tok);
    out.path = path_tok;
    if (out.path.empty() || out.path[0] != '/') {
        return false;
    }

    size_t pos = (line_end == std::string::npos) ? header_block.size() : (line_end + 1U);
    while (pos < header_block.size()) {
        const size_t next = header_block.find('\n', pos);
        const std::string line = trim_ascii(
            (next == std::string::npos)
                ? header_block.substr(pos)
                : header_block.substr(pos, next - pos)
        );
        pos = (next == std::string::npos) ? header_block.size() : (next + 1U);
        if (line.empty()) {
            continue;
        }
        const size_t colon = line.find(':');
        if (colon != std::string::npos) {
            out.headers.push_back({
                trim_ascii(line.substr(0U, colon)),
                trim_ascii(line.substr(colon + 1U))
            });
        }
    }
    return true;
}

static std::string serialize_http_response(const HttpResponse& resp) {
    std::string out = "HTTP/1.1 " + std::to_string(resp.status_code) + " " +
                      resp.reason_phrase + "\r\n";
    for (const HttpHeader& header : resp.headers) {
        out += header.name + ": " + header.value + "\r\n";
    }
    out += "Connection: close\r\n\r\n";
    out += resp.body;
    return out;
}

static std::string handle_raw_http(const std::string& raw_request) {
    sync_telemetry_and_safety();
    HttpRequest req;
    if (!parse_http_request(raw_request, req)) {
        ++g_state.request_count;
        apply_hardware_outputs();
        return serialize_http_response(
            make_json_response(400U, "Bad Request", "{\"error\":\"malformed_request\"}")
        );
    }
    const HttpResponse resp = g_router.dispatch(req, g_state.request_count);
    apply_hardware_outputs();
    return serialize_http_response(resp);
}

static void server_init() {
    pinMode(cfg::PIN_EXT_FAULT, INPUT_PULLUP);
    pinMode(cfg::PIN_PUMP_OUT, OUTPUT);
    pinMode(cfg::PIN_LOCKOUT_LED, OUTPUT);

    g_state = TelemetryState{};
    g_state.setpoint_c = 25.0f;
    g_state.pump_enabled = false;
    g_state.safety_lockout = false;
    g_state.request_count = 0UL;
    register_telemetry_routes(g_router, g_state);
    sync_telemetry_and_safety();
    apply_hardware_outputs();
    g_server.begin();
}

static void server_step() {
    sync_telemetry_and_safety();
    apply_hardware_outputs();

    WiFiClient client = g_server.available();
    if (!client) {
        return;
    }

    std::string raw;
    const uint32_t deadline = millis() + 50UL;
    while (client.connected() && millis() < deadline) {
        while (client.available() > 0) {
            raw.push_back(static_cast<char>(client.read()));
        }
        if (raw.find("\r\n\r\n") != std::string::npos) {
            break;
        }
    }
    while (client.available() > 0) {
        raw.push_back(static_cast<char>(client.read()));
    }

    if (!raw.empty()) {
        const std::string reply = handle_raw_http(raw);
        client.write(reinterpret_cast<const uint8_t*>(reply.data()), reply.size());
    }
    client.stop();
}

} // namespace app

void setup() {
    Serial.begin(115200UL);
    app::server_init();
}

void loop() {
    app::server_step();
}
