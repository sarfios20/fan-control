// ESP32 Multi-Fan PWM Controller
// Listens on serial (115200 baud) for commands:
//   PCT:<fan>:<0-100>  — set fan speed as percentage
//   PWM:<fan>:<0-255>  — set fan duty cycle directly
//   GET:<fan>          — report current duty for one fan
//   GET                — report all fans: OK:case=<d>,cpu=<d>,gpu=<d>
// Fan names: case, cpu, gpu
// Responds with "OK:<value>\n" or "ERR:<msg>\n"

#include <Arduino.h>

static const int PWM_FREQ = 25000;  // 25kHz — standard for 4-pin fans
static const int PWM_RESOLUTION = 8; // 0-255

struct Fan {
  const char* name;
  int pin;
  uint8_t duty;
};

static Fan fans[] = {
  {"case", 18, 0},
  {"cpu",  19, 0},
  {"gpu",  25, 0},
};
static const int NUM_FANS = sizeof(fans) / sizeof(fans[0]);

static String inputBuffer = "";

Fan* findFan(const String& name) {
  for (int i = 0; i < NUM_FANS; i++) {
    if (name == fans[i].name) return &fans[i];
  }
  return nullptr;
}

void setup() {
  Serial.begin(115200);

  for (int i = 0; i < NUM_FANS; i++) {
    ledcAttach(fans[i].pin, PWM_FREQ, PWM_RESOLUTION);
    ledcWrite(fans[i].pin, 0);
  }

  Serial.println("OK:ready");
}

void loop() {
  while (Serial.available()) {
    char c = Serial.read();
    if (c == '\n' || c == '\r') {
      inputBuffer.trim();
      if (inputBuffer.length() > 0) {
        handleCommand(inputBuffer);
      }
      inputBuffer = "";
    } else {
      inputBuffer += c;
    }
  }
}

void handleCommand(const String& cmd) {
  if (cmd.startsWith("PCT:")) {
    // PCT:cpu:50
    String rest = cmd.substring(4);
    int sep = rest.indexOf(':');
    if (sep < 0) { Serial.println("ERR:format PCT:<fan>:<0-100>"); return; }
    String name = rest.substring(0, sep);
    int pct = rest.substring(sep + 1).toInt();
    Fan* fan = findFan(name);
    if (!fan) { Serial.println("ERR:unknown fan"); return; }
    if (pct < 0 || pct > 100) { Serial.println("ERR:range 0-100"); return; }
    fan->duty = (uint8_t)map(pct, 0, 100, 0, 255);
    ledcWrite(fan->pin, fan->duty);
    Serial.print("OK:");
    Serial.println(fan->duty);

  } else if (cmd.startsWith("PWM:")) {
    // PWM:cpu:128
    String rest = cmd.substring(4);
    int sep = rest.indexOf(':');
    if (sep < 0) { Serial.println("ERR:format PWM:<fan>:<0-255>"); return; }
    String name = rest.substring(0, sep);
    int val = rest.substring(sep + 1).toInt();
    Fan* fan = findFan(name);
    if (!fan) { Serial.println("ERR:unknown fan"); return; }
    if (val < 0 || val > 255) { Serial.println("ERR:range 0-255"); return; }
    fan->duty = (uint8_t)val;
    ledcWrite(fan->pin, fan->duty);
    Serial.print("OK:");
    Serial.println(fan->duty);

  } else if (cmd.startsWith("GET:")) {
    // GET:cpu
    String name = cmd.substring(4);
    Fan* fan = findFan(name);
    if (!fan) { Serial.println("ERR:unknown fan"); return; }
    Serial.print("OK:");
    Serial.println(fan->duty);

  } else if (cmd == "GET") {
    // GET — return all
    Serial.print("OK:");
    for (int i = 0; i < NUM_FANS; i++) {
      if (i > 0) Serial.print(",");
      Serial.print(fans[i].name);
      Serial.print("=");
      Serial.print(fans[i].duty);
    }
    Serial.println();

  } else {
    Serial.println("ERR:unknown command");
  }
}
