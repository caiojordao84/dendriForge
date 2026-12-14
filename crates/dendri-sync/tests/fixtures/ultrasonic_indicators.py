import time
from machine import Pin, PWM, time_pulse_us

SENSOR1 = 13
SENSOR2 = 12
SENSOR3 = 11
SENSOR4 = 10
BUZZER = 26  # GP26 (equivalente a canal analógico ADC0 no Pi Pico)
FREQ_BUZZER = 1200

# LEDs por sensor (Vermelho, Amarelo, Verde)
LED_R1 = 5
LED_A1 = 6
LED_V1 = 7
LED_R2 = 8
LED_A2 = 9
LED_V2 = 2
LED_R3 = 3
LED_A3 = 4
LED_V3 = 27  # GP27 (equivalente a ADC1 no Pi Pico)
LED_R4 = 28  # GP28 (equivalente a ADC2 no Pi Pico)
LED_A4 = 14
LED_V4 = 15

VELOCIDADE = 0.01723  # cm por µs (ida e volta já considerada)
TIMEOUT_ECO = 15000  # µs (limite do pulseIn, ~258 cm)
INTERVALO = 40  # ms entre medições (um sensor de cada vez)
TOLERANCIA = 2  # ignora variações de ±2 cm no serial
FALHAS_MAX = 3  # leituras sem eco seguidas para dar o sensor como "fora"

# Limites das zonas (cm)
LIM_1 = 230  # acima: só verde
LIM_2 = 130  # 130..230: verde + amarelo
LIM_3 = 70  # 70..130: amarelo (bipe lento)
LIM_4 = 40  # 40..70: amarelo + vermelho (bipe rápido); até 40: vermelho fixo
BIPES_LENTO = 1  # bipes por segundo
BIPES_RAPIDO = 4  # bipes por segundo

sensores = [SENSOR1, SENSOR2, SENSOR3, SENSOR4]
led_vermelho_pins = [LED_R1, LED_R2, LED_R3, LED_R4]
led_amarelo_pins = [LED_A1, LED_A2, LED_A3, LED_A4]
led_verde_pins = [LED_V1, LED_V2, LED_V3, LED_V4]

mensagens = [
    "Sem obstáculos próximos.",
    "Aproximação inicial (ainda distante).",
    "Atenção, reduzir velocidade.",
    "Cuidado extremo, muito próximo.",
    "ZONA DE PARAGEM! Trave imediatamente.",
]

distancia = [0, 0, 0, 0]  # cm filtrados (0 = sem eco / fora de alcance)
falhas = [0, 0, 0, 0]
dist_anterior = [-100, -100, -100, -100]
zona_anterior = [-1, -1, -1, -1]
sensor_atual = 0
buzz_on = 0
ultima_medicao = 0
proximo_toggle = 0  # instante da próxima troca do buzzer

led_vermelho = []
led_amarelo = []
led_verde = []
buzzer_pwm = None


# Envia o pulso e devolve a distância em cm (0 = sem eco)
def ler_distancia_ultrassonica(pino):
    trig_echo = Pin(pino, Pin.OUT)  # Limpa o trigger
    trig_echo.value(0)
    time.sleep_us(2)
    trig_echo.value(1)  # Pulso de 10 µs
    time.sleep_us(10)
    trig_echo.value(0)
    trig_echo.init(Pin.IN)
    duracao = time_pulse_us(trig_echo, 1, TIMEOUT_ECO)
    if duracao < 0:
        return 0
    return int(VELOCIDADE * duracao)


# Zona da distância: 0 = só verde ... 4 = paragem (sem eco conta como sem obstáculos)
def zona(cm):
    if cm <= 0 or cm > LIM_1:
        return 0
    elif cm > LIM_2:
        return 1
    elif cm > LIM_3:
        return 2
    elif cm > LIM_4:
        return 3
    else:
        return 4


# Mede um sensor de cada vez e filtra o ruído
def medir():
    global sensor_atual, ultima_medicao
    agora = time.ticks_ms()
    if time.ticks_diff(agora, ultima_medicao) >= INTERVALO:
        ultima_medicao = agora
        nova = ler_distancia_ultrassonica(sensores[sensor_atual])
        if nova > 0:
            falhas[sensor_atual] = 0
            distancia[sensor_atual] = (
                (distancia[sensor_atual] * 3 + nova) // 4  # média suave
                if distancia[sensor_atual] > 0
                else nova
            )
        else:
            falhas[sensor_atual] += 1
            if falhas[sensor_atual] >= FALHAS_MAX:
                distancia[sensor_atual] = 0  # só dá como "fora" após várias falhas
        sensor_atual = (sensor_atual + 1) % 4


# Índice do sensor com menor distância válida (-1 se nenhum)
def sensor_mais_proximo():
    melhor = -1
    for i in range(4):
        if distancia[i] > 0 and (melhor < 0 or distancia[i] < distancia[melhor]):
            melhor = i
    return melhor


# Liga/desliga o som só quando o estado muda (evita reiniciar o tone)
def ligar_buzzer(ligado):
    global buzz_on
    ligado_int = 1 if ligado else 0
    if ligado_int != buzz_on:
        buzz_on = ligado_int
        if ligado_int:
            buzzer_pwm.freq(FREQ_BUZZER)
            buzzer_pwm.duty_u16(32768)  # ~50% duty cycle
        else:
            buzzer_pwm.duty_u16(0)


# Cada sensor controla os seus 3 LEDs conforme a zona
def atualizar_leds():
    for i in range(4):
        z = zona(distancia[i])
        led_verde[i].value(1 if z <= 1 else 0)  # zonas 0 e 1
        led_amarelo[i].value(1 if (1 <= z <= 3) else 0)  # zonas 1, 2 e 3
        led_vermelho[i].value(1 if z >= 3 else 0)  # zonas 3 e 4


# O sensor mais próximo controla o buzzer
def atualizar_buzzer():
    global proximo_toggle
    i = sensor_mais_proximo()
    z = 0 if i < 0 else zona(distancia[i])
    agora = time.ticks_ms()

    if z <= 1:
        ligar_buzzer(0)  # silêncio
    elif z == 4:
        ligar_buzzer(1)  # som contínuo
    elif time.ticks_diff(agora, proximo_toggle) >= 0:  # zona 2 (lento) ou zona 3 (rápido)
        ligar_buzzer(not buzz_on)  # troca só no instante certo
        intervalo_toggle = 1000 // (BIPES_LENTO if z == 2 else BIPES_RAPIDO) // 2
        proximo_toggle = time.ticks_add(agora, intervalo_toggle)


# Escreve no serial só o sensor cuja distância (ou zona) mudou
def imprimir_serial():
    for i in range(4):
        z = zona(distancia[i])
        if abs(distancia[i] - dist_anterior[i]) > TOLERANCIA or z != zona_anterior[i]:
            if distancia[i] > 0:
                info_dist = f"{distancia[i]}cm"
            else:
                info_dist = "sem eco"
            print(f"S{i + 1}: {info_dist} | {mensagens[z]}")
            dist_anterior[i] = distancia[i]
            zona_anterior[i] = z


def setup():
    global led_vermelho, led_amarelo, led_verde, buzzer_pwm
    for i in range(4):
        led_vermelho.append(Pin(led_vermelho_pins[i], Pin.OUT))
        led_amarelo.append(Pin(led_amarelo_pins[i], Pin.OUT))
        led_verde.append(Pin(led_verde_pins[i], Pin.OUT))
    buzzer_pwm = PWM(Pin(BUZZER))
    buzzer_pwm.duty_u16(0)


def loop():
    while True:
        medir()
        atualizar_leds()
        atualizar_buzzer()
        imprimir_serial()


setup()
loop()