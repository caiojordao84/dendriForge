#include <Arduino.h>
#include <esp_camera.h>
#include <esp_timer.h>

#include "protocol.h"
#include "vision.h"

namespace {

constexpr int UART_RX = 33;
constexpr int UART_TX = 4;
constexpr uint32_t PUBLISH_MS = 100UL;
constexpr uint64_t MAX_FRAME_AGE_US = 150'000ULL;
bool camera_ready = false;
uint32_t last_publish_ms = 0UL;
uint8_t sequence = 0U;

bool start_camera() {
    // Pin assignments for the ELEGOO WROVER Camera V1.2 with OV2640.
    camera_config_t board{};
    board.pin_pwdn = -1;
    board.pin_reset = 15;
    board.pin_xclk = 27;
    board.pin_sccb_sda = 22;
    board.pin_sccb_scl = 23;
    board.pin_d0 = 32;
    board.pin_d1 = 35;
    board.pin_d2 = 34;
    board.pin_d3 = 5;
    board.pin_d4 = 39;
    board.pin_d5 = 18;
    board.pin_d6 = 36;
    board.pin_d7 = 19;
    board.pin_vsync = 25;
    board.pin_href = 26;
    board.pin_pclk = 21;
    board.xclk_freq_hz = 20'000'000;
    board.ledc_timer = LEDC_TIMER_0;
    board.ledc_channel = LEDC_CHANNEL_0;
    board.pixel_format = PIXFORMAT_GRAYSCALE;
    board.frame_size = FRAMESIZE_QQVGA;
    board.fb_count = 1;
    board.fb_location = CAMERA_FB_IN_DRAM;
    board.grab_mode = CAMERA_GRAB_WHEN_EMPTY;
    return esp_camera_init(&board) == ESP_OK;
}

cpp025::GuideReading perceive() {
    if (!camera_ready) {
        return {false, 0};
    }
    camera_fb_t* frame = esp_camera_fb_get();
    if (frame == nullptr) {
        return {false, 0};
    }
    const uint64_t captured_us = static_cast<uint64_t>(frame->timestamp.tv_sec) *
                                 1'000'000ULL + frame->timestamp.tv_usec;
    const uint64_t now_us = static_cast<uint64_t>(esp_timer_get_time());
    cpp025::GuideReading result{false, 0};
    if (frame->format == PIXFORMAT_GRAYSCALE && frame->width == 160U && frame->height == 120U &&
        now_us >= captured_us && now_us - captured_us <= MAX_FRAME_AGE_US) {
        result = cpp025::detect_guide({frame->buf, frame->len, 160U, 120U});
    }
    esp_camera_fb_return(frame);
    return result;
}

} // namespace

void setup() {
    Serial2.begin(cpp025::LINK_BAUD, SERIAL_8N1, UART_RX, UART_TX);
    camera_ready = start_camera();
    last_publish_ms = millis() - PUBLISH_MS;
}

void loop() {
    const uint32_t now_ms = millis();
    if (now_ms - last_publish_ms < PUBLISH_MS ||
        Serial2.availableForWrite() < cpp025::PACKET_SIZE) {
        return;
    }
    const cpp025::GuideReading guide = perceive();
    uint8_t packet[cpp025::PACKET_SIZE];
    cpp025::encode_observation({sequence, guide.valid, guide.offset}, packet);
    Serial2.write(packet, sizeof(packet));
    sequence = (sequence + 1U) & cpp025::SEQUENCE_MASK;
    last_publish_ms = millis();
}
