#include "../CPP-025/core/protocol.cpp"
#include "../CPP-025/core/controller.cpp"
#include "../CPP-025/core/vision.cpp"

#include <cassert>
#include <filesystem>
#include <fstream>
#include <string>
#include <vector>

namespace {
using namespace cpp025;

GuideReading read_frame(const char* name) {
    const auto folder = std::filesystem::path(__FILE__).parent_path() / "../CPP-025/frames";
    std::ifstream input(folder / name);
    std::string magic;
    uint16_t width = 0;
    uint16_t height = 0;
    unsigned max_value = 0;
    input >> magic >> width >> height >> max_value;
    assert(input && magic == "P2" && max_value == 255);
    std::vector<uint8_t> pixels;
    unsigned value = 0;
    while (input >> value) {
        assert(value <= 255);
        pixels.push_back(static_cast<uint8_t>(value));
    }
    assert(input.eof() && pixels.size() == static_cast<size_t>(width) * height);
    return detect_guide({pixels.data(), pixels.size(), width, height});
}

void send(MotionController& controller, uint32_t now_ms, uint8_t sequence,
          GuideReading reading, bool corrupt = false) {
    uint8_t packet[PACKET_SIZE];
    encode_observation({sequence, reading.valid, reading.offset}, packet);
    if (corrupt) {
        packet[5] ^= 1U;
    }
    for (uint8_t byte : packet) {
        controller.receive(byte, now_ms);
    }
}

void expect(MotionController& controller, uint32_t now_ms, uint8_t left, uint8_t right) {
    const MotorCommand command = controller.command(now_ms);
    assert(command.left == left && command.right == right);
}

void check_wire() {
    uint8_t packet[PACKET_SIZE];
    encode_observation({127, true, 34}, packet);
    const uint8_t golden[]{0xa5U, 0x7fU, 0x01U, 0x61U, 0x01U, 0x05U};
    ObservationDecoder decoder;
    Observation decoded{};
    assert(!decoder.push(0x55U, decoded));
    assert(!decoder.push(packet[0], decoded));
    assert(!decoder.push(packet[1], decoded));
    for (uint8_t i = 0; i < PACKET_SIZE; ++i) {
        assert(packet[i] == golden[i]);
        assert(decoder.push(packet[i], decoded) == (i == PACKET_SIZE - 1));
    }
    assert(decoded.sequence == 127 && decoded.valid && decoded.offset == 34);

    packet[5] ^= 1U;
    for (uint8_t byte : packet) {
        assert(!decoder.push(byte, decoded));
    }
    encode_observation({0, false, 34}, packet);
    for (uint8_t i = 0; i < PACKET_SIZE; ++i) {
        assert(decoder.push(packet[i], decoded) == (i == PACKET_SIZE - 1));
    }
    assert(decoded.sequence == 0 && !decoded.valid && decoded.offset == 0);
}

void check_perception_and_motion() {
    const GuideReading left = read_frame("left.pgm");
    const GuideReading center = read_frame("center.pgm");
    const GuideReading right = read_frame("right.pgm");
    const GuideReading blank = read_frame("blank.pgm");
    assert(left.valid && left.offset == -34);
    assert(center.valid && center.offset == 0);
    assert(right.valid && right.offset == 34);
    assert(!blank.valid && !read_frame("dark.pgm").valid);
    const uint8_t truncated[4] = {};
    assert(!detect_guide({truncated, sizeof(truncated), 12, 12}).valid);

    MotionController controller;
    assert(echo_distance_mm(3480) == 600);
    assert(echo_distance_mm(0) == 0 && echo_distance_mm(25000) == 0);
    controller.range_sample(echo_distance_mm(3480), 0);
    send(controller, 0, 126, left);
    expect(controller, 50, 0, 0);
    send(controller, 100, 127, center);
    expect(controller, 100, 120, 120);
    controller.range_sample(600, 175);
    send(controller, 200, 0, right);
    expect(controller, 200, 137, 103);

    controller.range_sample(400, 205);
    assert(controller.filtered_distance_mm() == 550);
    expect(controller, 205, 81, 47);
    controller.range_sample(200, 210);
    assert(controller.filtered_distance_mm() == 463);
    expect(controller, 210, 0, 0);
    controller.range_sample(600, 230);
    send(controller, 250, 1, blank);
    expect(controller, 250, 0, 0);
    send(controller, 260, 2, left);
    expect(controller, 260, 0, 0);
    send(controller, 360, 3, left);
    expect(controller, 360, 103, 137);
    expect(controller, 380, 0, 0); // Last range sample expired.
    controller.range_sample(600, 400);
    expect(controller, 400, 103, 137);
    controller.range_sample(0, 401);
    expect(controller, 401, 0, 0);
}

void check_watchdog_and_wrap() {
    MotionController controller;
    constexpr uint32_t start = UINT32_MAX - 100U;
    const GuideReading center{true, 0};
    send(controller, start, 20, center);
    send(controller, start + 100U, 21, center);
    controller.range_sample(600, start + 100U);
    expect(controller, start + 100U, 120, 120);
    send(controller, start + 200U, 21, center); // Repeated sequence.
    send(controller, start + 250U, 20, center); // Older sequence.
    send(controller, start + 300U, 22, center, true);
    controller.range_sample(600, start + 350U);
    expect(controller, start + 399U, 120, 120);
    expect(controller, start + 400U, 0, 0);

    send(controller, start + 410U, 0, center); // Sender restarted.
    expect(controller, start + 420U, 0, 0);
    send(controller, start + 450U, 1, center);
    expect(controller, start + 450U, 120, 120);
}
} // namespace

int main() {
    check_wire();
    check_perception_and_motion();
    check_watchdog_and_wrap();
}
