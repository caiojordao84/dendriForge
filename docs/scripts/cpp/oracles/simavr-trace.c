#include <assert.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <simavr/avr_adc.h>
#include <simavr/avr_ioport.h>
#include <simavr/avr_spi.h>
#include <simavr/avr_uart.h>
#include <simavr/sim_elf.h>
#include <simavr/sim_io.h>
#include <simavr/sim_irq.h>

#define CYCLES_PER_US 16

typedef struct {
    avr_t *avr;
    const char *name;
    int last;
} PinTrace;

typedef struct {
    uint64_t time_us;
    char kind;
    unsigned address;
    unsigned value;
} Event;

static void pin_change(struct avr_irq_t *irq, uint32_t value, void *param) {
    (void)irq;
    PinTrace *trace = param;
    const int level = (int)(value & 1U);
    if (level != trace->last) {
        printf("PIN %llu %s %d\n", (unsigned long long)trace->avr->cycle,
               trace->name, level);
        trace->last = level;
    }
}

static void serial_byte(struct avr_irq_t *irq, uint32_t value, void *param) {
    (void)irq;
    const avr_t *avr = param;
    printf("UART %llu %u\n", (unsigned long long)avr->cycle,
           (unsigned)(value & 255U));
}

static void spi_byte(struct avr_irq_t *irq, uint32_t value, void *param) {
    (void)irq;
    const avr_t *avr = param;
    printf("SPI %llu %u\n", (unsigned long long)avr->cycle,
           (unsigned)(value & 255U));
}

static void apply_event(avr_t *avr, Event event,
                        avr_ioport_external_t *external) {
    if (event.kind == 'R') {
        assert(event.address <= avr->ramend);
        printf("REG %llu %u %u\n", (unsigned long long)avr->cycle,
               event.address, avr->data[event.address]);
    } else if (event.kind == 'U') {
        assert(event.address == 0 && event.value <= 255);
        avr_irq_t *irq =
            avr_io_getirq(avr, AVR_IOCTL_UART_GETIRQ('0'), UART_IRQ_INPUT);
        assert(irq);
        avr_raise_irq(irq, event.value);
    } else if (event.kind == 'A') {
        assert(event.address <= 7 && event.value <= 5000);
        avr_irq_t *irq =
            avr_io_getirq(avr, AVR_IOCTL_ADC_GETIRQ, event.address);
        assert(irq);
        avr_raise_irq(irq, event.value);
    } else {
        assert(event.kind >= 'B' && event.kind <= 'D' && event.address < 8 &&
               event.value <= 1);
        avr_ioport_external_t *port = &external[event.kind - 'B'];
        const unsigned bit = 1U << event.address;
        port->mask |= bit;
        port->value = (port->value & ~bit) | (event.value << event.address);
        assert(avr_ioctl(avr, AVR_IOCTL_IOPORT_SET_EXTERNAL(event.kind),
                         port) == 0);
        avr_irq_t *irq = avr_io_getirq(avr, AVR_IOCTL_IOPORT_GETIRQ(event.kind),
                                       event.address);
        assert(irq);
        avr_raise_irq(irq, event.value);
    }
}

static int read_event(FILE *file, Event *event) {
    unsigned long long time_us;
    const int count = fscanf(file, "%llu %c %u %u", &time_us, &event->kind,
                             &event->address, &event->value);
    if (count == EOF) {
        return 0;
    }
    assert(count == 4);
    event->time_us = time_us;
    return 1;
}

int main(int argc, char **argv) {
    if (argc < 4) {
        fprintf(stderr,
                "Uso: %s firmware.elf fim_us eventos.txt [B5 C0 D2 ... UART SPI]\n",
                argv[0]);
        return 2;
    }
    elf_firmware_t firmware = {0};
    assert(elf_read_firmware(argv[1], &firmware) == 0);
    firmware.frequency = 16000000;
    firmware.vcc = firmware.avcc = firmware.aref = 5000;
    avr_t *avr = avr_make_mcu_by_name("atmega328p");
    assert(avr && avr_init(avr) == 0);
    avr_load_firmware(avr, &firmware);
    avr->log = LOG_NONE;
    uint32_t uart_flags = 0;
    avr_ioctl(avr, AVR_IOCTL_UART_SET_FLAGS('0'), &uart_flags);

    PinTrace *pins = calloc((size_t)argc, sizeof(*pins));
    assert(pins);
    for (int i = 4; i < argc; ++i) {
        if (strcmp(argv[i], "UART") == 0) {
            avr_irq_t *irq =
                avr_io_getirq(avr, AVR_IOCTL_UART_GETIRQ('0'), UART_IRQ_OUTPUT);
            assert(irq);
            avr_irq_register_notify(irq, serial_byte, avr);
        } else if (strcmp(argv[i], "SPI") == 0) {
            avr_irq_t *irq =
                avr_io_getirq(avr, AVR_IOCTL_SPI_GETIRQ(0), SPI_IRQ_OUTPUT);
            assert(irq);
            avr_irq_register_notify(irq, spi_byte, avr);
        } else {
            const char *name = argv[i];
            assert(strlen(name) == 2 && name[0] >= 'B' && name[0] <= 'D' &&
                   name[1] >= '0' && name[1] <= '7');
            avr_irq_t *irq = avr_io_getirq(
                avr, AVR_IOCTL_IOPORT_GETIRQ(name[0]), name[1] - '0');
            assert(irq);
            pins[i] = (PinTrace){avr, name, -1};
            avr_irq_register_notify(irq, pin_change, &pins[i]);
        }
    }

    FILE *events = fopen(argv[3], "r");
    assert(events);
    Event next = {0};
    avr_ioport_external_t external[3] = {0};
    int pending = read_event(events, &next);
    const uint64_t end = strtoull(argv[2], NULL, 10) * CYCLES_PER_US;
    while (avr->cycle < end) {
        while (pending && next.time_us <= avr->cycle / CYCLES_PER_US) {
            apply_event(avr, next, external);
            pending = read_event(events, &next);
        }
        const int state = avr_run(avr);
        assert(state != cpu_Done && state != cpu_Crashed);
    }
    assert(!pending);
    fclose(events);
    avr_terminate(avr);
    free(pins);
    return 0;
}
