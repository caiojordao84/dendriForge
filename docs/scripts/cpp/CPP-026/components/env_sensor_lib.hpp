#pragma once

/**
 * @file env_sensor_lib.hpp
 * @brief Simulated external I2C environmental sensor library (SHT3x-compatible, CPP-026).
 */

#include <stddef.h>
#include <stdint.h>

namespace ext_sensor {

constexpr uint8_t DEFAULT_I2C_ADDR = 0x44U;
constexpr size_t FRAME_BYTES = 6U;

struct RawSample {
    float temperature_c = 0.0f;
    float humidity_pct = 0.0f;
    bool valid = false;
};

class ITransport {
public:
    virtual ~ITransport() = default;
    virtual bool read_registers(uint8_t addr, uint8_t* out, size_t len) = 0;
};

/**
 * @brief Computes SHT3x CRC-8 (polynomial 0x31, initial value 0xFF, no final XOR).
 */
inline uint8_t crc8_sht3x(const uint8_t* data, size_t len) {
    uint8_t crc = 0xFFU;
    for (size_t i = 0U; i < len; ++i) {
        crc ^= data[i];
        for (uint8_t bit = 0U; bit < 8U; ++bit) {
            if ((crc & 0x80U) != 0U) {
                crc = static_cast<uint8_t>((crc << 1U) ^ 0x31U);
            } else {
                crc = static_cast<uint8_t>(crc << 1U);
            }
        }
    }
    return crc;
}

/**
 * @brief External environmental sensor driver decoupling bus transport from decoding.
 */
class EnvSensorDriver final {
public:
    explicit EnvSensorDriver(ITransport& transport, uint8_t i2c_addr = DEFAULT_I2C_ADDR)
        : transport_(transport), i2c_addr_(i2c_addr) {}

    bool read(RawSample& out) {
        out = RawSample{0.0f, 0.0f, false};

        uint8_t frame[FRAME_BYTES] = {};
        if (!transport_.read_registers(i2c_addr_, frame, sizeof(frame))) {
            return false;
        }
        if (crc8_sht3x(frame, 2U) != frame[2] ||
            crc8_sht3x(frame + 3U, 2U) != frame[5]) {
            return false;
        }

        const uint16_t raw_t = static_cast<uint16_t>(
            (static_cast<uint16_t>(frame[0]) << 8U) | static_cast<uint16_t>(frame[1])
        );
        const uint16_t raw_rh = static_cast<uint16_t>(
            (static_cast<uint16_t>(frame[3]) << 8U) | static_cast<uint16_t>(frame[4])
        );

        const float temp_c = -45.0f + (175.0f * (static_cast<float>(raw_t) / 65535.0f));
        const float rh_pct = 100.0f * (static_cast<float>(raw_rh) / 65535.0f);

        if (temp_c < -40.0f || temp_c > 85.0f || rh_pct < 0.0f || rh_pct > 100.0f) {
            return false;
        }

        out.temperature_c = temp_c;
        out.humidity_pct = rh_pct;
        out.valid = true;
        return true;
    }

    uint8_t address() const { return i2c_addr_; }

private:
    ITransport& transport_;
    uint8_t i2c_addr_;
};

} // namespace ext_sensor
