#ifndef CTRL_PLATFORM_CONFIG_H
#define CTRL_PLATFORM_CONFIG_H

/**
 * @file platform_config.h
 * @brief Cross-target platform macros, preprocessor constructs, and linkage (CPP-027).
 */

/* Null preprocessing directive */
#

#if defined(__has_include)
#  if __has_include(<stdint.h>)
#    include <stdint.h>
#  else
#    error "CPP-027: <stdint.h> is required"
#  endif
#  if __has_include(<stddef.h>)
#    include <stddef.h>
#  endif
#else
#  include <stdint.h>
#  include <stddef.h>
#endif

_Pragma("GCC diagnostic push")
_Pragma("GCC diagnostic pop")

#define CTRL_TEMP_SCRATCH_MACRO 1
#undef CTRL_TEMP_SCRATCH_MACRO

#define CTRL_STR_IMPL(x) #x
#define CTRL_STR(x) CTRL_STR_IMPL(x)
#define CTRL_JOIN_IMPL(a, b) a##b
#define CTRL_JOIN(a, b) CTRL_JOIN_IMPL(a, b)
#define CTRL_CLAMP(v, lo, hi) (((v) < (lo)) ? (lo) : (((v) > (hi)) ? (hi) : (v)))
#define CTRL_FIRST_OR_SUM(first, ...) ((first) + (__VA_ARGS__))

/* Normalize host override macros and Arduino core architecture macros */
#if defined(CTRL_TARGET_UNO)
#  define CTRL_SEL_UNO 1
#elif defined(ARDUINO_ARCH_AVR) && !defined(CTRL_TARGET_ESP32) && !defined(CTRL_TARGET_PICO)
#  define CTRL_SEL_UNO 1
#else
#  define CTRL_SEL_UNO 0
#endif

#if defined(CTRL_TARGET_ESP32)
#  define CTRL_SEL_ESP32 1
#elif defined(ARDUINO_ARCH_ESP32) && !defined(CTRL_TARGET_UNO) && !defined(CTRL_TARGET_PICO)
#  define CTRL_SEL_ESP32 1
#else
#  define CTRL_SEL_ESP32 0
#endif

#if defined(CTRL_TARGET_PICO)
#  define CTRL_SEL_PICO 1
#elif defined(ARDUINO_ARCH_RP2040) && !defined(CTRL_TARGET_UNO) && !defined(CTRL_TARGET_ESP32)
#  define CTRL_SEL_PICO 1
#else
#  define CTRL_SEL_PICO 0
#endif

#if (CTRL_SEL_UNO + CTRL_SEL_ESP32 + CTRL_SEL_PICO) > 1
#  error "CPP-027: conflicting target platform macros defined"
#elif (CTRL_SEL_UNO + CTRL_SEL_ESP32 + CTRL_SEL_PICO) == 0
#  error "CPP-027: unsupported or unspecified target platform"
#endif

#if CTRL_SEL_UNO
#  define CTRL_TARGET_TOKEN UNO
#  define CTRL_TARGET_ID 1U
#  define CTRL_TARGET_NAME CTRL_STR(CTRL_TARGET_TOKEN)
#  define CTRL_ADC_BITS 10U
#  define CTRL_ADC_MAX 1023U
#  define CTRL_VREF_MV 5000U
#  define CTRL_PWM_BITS 8U
#  define CTRL_PWM_MAX 255U
#  define CTRL_PWM_FREQ_HZ 490UL
#  define CTRL_PWM_MAX_CHANNELS 6U
#  define CTRL_PIN_ADC 0U
#  define CTRL_PIN_ENABLE 2U
#  define CTRL_PIN_REV 3U
#  define CTRL_PIN_DIR 8U
#  define CTRL_PIN_PWM 9U
#  define CTRL_PIN_FAULT 10U
#elif CTRL_SEL_ESP32
#  define CTRL_TARGET_TOKEN ESP32
#  define CTRL_TARGET_ID 2U
#  define CTRL_TARGET_NAME CTRL_STR(CTRL_TARGET_TOKEN)
#  define CTRL_ADC_BITS 12U
#  define CTRL_ADC_MAX 4095U
#  define CTRL_VREF_MV 3300U
#  define CTRL_PWM_BITS 10U
#  define CTRL_PWM_MAX 1023U
#  define CTRL_PWM_FREQ_HZ 5000UL
#  define CTRL_PWM_MAX_CHANNELS 16U
#  define CTRL_PIN_ADC 34U
#  define CTRL_PIN_ENABLE 27U
#  define CTRL_PIN_REV 32U
#  define CTRL_PIN_DIR 26U
#  define CTRL_PIN_PWM 25U
#  define CTRL_PIN_FAULT 14U
#elif CTRL_SEL_PICO
#  define CTRL_TARGET_TOKEN PICO
#  define CTRL_TARGET_ID 3U
#  define CTRL_TARGET_NAME CTRL_STR(CTRL_TARGET_TOKEN)
#  define CTRL_ADC_BITS 12U
#  define CTRL_ADC_MAX 4095U
#  define CTRL_VREF_MV 3300U
#  define CTRL_PWM_BITS 12U
#  define CTRL_PWM_MAX 4095U
#  define CTRL_PWM_FREQ_HZ 20000UL
#  define CTRL_PWM_MAX_CHANNELS 16U
#  define CTRL_PIN_ADC 26U
#  define CTRL_PIN_ENABLE 14U
#  define CTRL_PIN_REV 13U
#  define CTRL_PIN_DIR 16U
#  define CTRL_PIN_PWM 15U
#  define CTRL_PIN_FAULT 17U
#endif

#ifdef __cplusplus
extern "C" {
#endif

uint16_t ctrl_adc_to_permille(uint16_t raw_adc, uint16_t adc_max);
uint16_t ctrl_scale_duty_raw(uint16_t logical_permille, uint16_t pwm_max);

#ifdef __cplusplus
}
#endif

extern uint32_t g_ctrl_tick_count;

#endif /* CTRL_PLATFORM_CONFIG_H */
