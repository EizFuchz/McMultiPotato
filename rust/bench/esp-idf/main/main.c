// The Rust `wifi_bench` firmware rebuilt on ESP-IDF, to compare the two on the same board.
//
// Install it with `wifi-bench <address> update <image>`. Any restart returns to the Rust firmware.
// Speaks the same protocol, except updates. Sending `R` to port 5001 restarts the board.

#include <inttypes.h>
#include <stdio.h>
#include <string.h>

#include "esp_event.h"
#include "esp_heap_caps.h"
#include "esp_log.h"
#include "esp_netif.h"
#include "esp_ota_ops.h"
#include "esp_system.h"
#include "esp_timer.h"
#include "esp_wifi.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "lwip/sockets.h"
#include "nvs_flash.h"

#define PLAYERS 4
#define PATTERN_LEN 251

static const char *TAG = "bench";
static uint8_t s_pattern[PATTERN_LEN * 6];
static volatile uint32_t s_failures;

static bool send_all(int sock, const void *data, size_t len)
{
    const uint8_t *next = data;
    while (len > 0) {
        ssize_t n = send(sock, next, len, 0);
        if (n <= 0) {
            return false;
        }
        next += n;
        len -= n;
    }
    return true;
}

static int listen_on(uint16_t port)
{
    struct sockaddr_in address = {
        .sin_family = AF_INET,
        .sin_port = htons(port),
        .sin_addr.s_addr = htonl(INADDR_ANY),
    };
    int sock = socket(AF_INET, SOCK_STREAM, 0);
    int on = 1;
    setsockopt(sock, SOL_SOCKET, SO_REUSEADDR, &on, sizeof(on));
    ESP_ERROR_CHECK(bind(sock, (struct sockaddr *)&address, sizeof(address)) == 0 ? ESP_OK : ESP_FAIL);
    ESP_ERROR_CHECK(listen(sock, PLAYERS) == 0 ? ESP_OK : ESP_FAIL);
    return sock;
}

static void run_test(int sock)
{
    uint8_t data[512];
    uint8_t command;
    ssize_t n;
    if (recv(sock, &command, 1, 0) != 1) {
        return;
    }
    switch (command) {
    case 'D':
        while (send_all(sock, s_pattern, sizeof(s_pattern))) {
        }
        break;
    case 'U':
        while (recv(sock, data, sizeof(data), 0) > 0) {
        }
        break;
    case 'E':
        while ((n = recv(sock, data, sizeof(data), 0)) > 0 && send_all(sock, data, n)) {
        }
        break;
    case 'P':
        if (recv(sock, &command, 1, 0) == 1) {
            esp_wifi_set_max_tx_power((int8_t)command);
            send_all(sock, "k", 1);
        }
        break;
    case 'R':
        esp_restart();
    }
}

static void stream_task(void *arg)
{
    int listener = (int)(intptr_t)arg;
    for (;;) {
        int sock = accept(listener, NULL, NULL);
        if (sock < 0) {
            continue;
        }
        int on = 1;
        struct timeval timeout = {.tv_sec = 10};
        setsockopt(sock, IPPROTO_TCP, TCP_NODELAY, &on, sizeof(on));
        setsockopt(sock, SOL_SOCKET, SO_SNDTIMEO, &timeout, sizeof(timeout));
        setsockopt(sock, SOL_SOCKET, SO_RCVTIMEO, &timeout, sizeof(timeout));
        run_test(sock);
        close(sock);
    }
}

static void status_task(void *arg)
{
    int listener = listen_on(5002);
    for (;;) {
        int sock = accept(listener, NULL, NULL);
        if (sock < 0) {
            continue;
        }
        wifi_ap_record_t ap = {0};
        int8_t power = 0;
        esp_wifi_sta_get_ap_info(&ap);
        esp_wifi_get_max_tx_power(&power);
        size_t size = heap_caps_get_total_size(MALLOC_CAP_8BIT);
        char line[200];
        int len = snprintf(line, sizeof(line),
                           "uptime_s=%" PRId64 " heap_size=%u heap_used=%u heap_peak=%u "
                           "wifi_failures=%" PRIu32 " rssi=%d power=%d channel=%d\n",
                           esp_timer_get_time() / 1000000, (unsigned)size,
                           (unsigned)(size - heap_caps_get_free_size(MALLOC_CAP_8BIT)),
                           (unsigned)(size - heap_caps_get_minimum_free_size(MALLOC_CAP_8BIT)),
                           s_failures, ap.rssi, power, ap.primary);
        send_all(sock, line, len);
        close(sock);
    }
}

static void on_event(void *arg, esp_event_base_t base, int32_t id, void *data)
{
    if (base == WIFI_EVENT && id == WIFI_EVENT_STA_START) {
        esp_wifi_connect();
    } else if (base == WIFI_EVENT && id == WIFI_EVENT_STA_DISCONNECTED) {
        s_failures++;
        esp_wifi_connect();
    } else if (base == IP_EVENT && id == IP_EVENT_STA_GOT_IP) {
        const ip_event_got_ip_t *event = data;
        ESP_LOGI(TAG, "Ready: " IPSTR, IP2STR(&event->ip_info.ip));
    }
}

void app_main(void)
{
    // Whatever happens next, a restart goes back to the Rust firmware in the other slot.
    ESP_ERROR_CHECK(esp_ota_set_boot_partition(esp_ota_get_next_update_partition(NULL)));

    for (size_t i = 0; i < sizeof(s_pattern); i++) {
        s_pattern[i] = i % PATTERN_LEN;
    }
    if (nvs_flash_init() != ESP_OK) {
        ESP_ERROR_CHECK(nvs_flash_erase());
        ESP_ERROR_CHECK(nvs_flash_init());
    }
    ESP_ERROR_CHECK(esp_netif_init());
    ESP_ERROR_CHECK(esp_event_loop_create_default());
    esp_netif_create_default_wifi_sta();

    wifi_init_config_t init = WIFI_INIT_CONFIG_DEFAULT();
    wifi_config_t wifi = {
        .sta = {.ssid = CONFIG_ESPSERVER_WIFI_SSID, .password = CONFIG_ESPSERVER_WIFI_PASSWORD},
    };
    ESP_ERROR_CHECK(esp_wifi_init(&init));
    ESP_ERROR_CHECK(esp_event_handler_register(WIFI_EVENT, ESP_EVENT_ANY_ID, on_event, NULL));
    ESP_ERROR_CHECK(esp_event_handler_register(IP_EVENT, IP_EVENT_STA_GOT_IP, on_event, NULL));
    ESP_ERROR_CHECK(esp_wifi_set_mode(WIFI_MODE_STA));
    ESP_ERROR_CHECK(esp_wifi_set_config(WIFI_IF_STA, &wifi));
    ESP_ERROR_CHECK(esp_wifi_start());
    ESP_ERROR_CHECK(esp_wifi_set_ps(WIFI_PS_NONE));
    ESP_ERROR_CHECK(esp_wifi_set_max_tx_power(20)); // See DEFAULT_POWER in the Rust firmware.

    int listener = listen_on(5001);
    for (int i = 0; i < PLAYERS; i++) {
        xTaskCreate(stream_task, "stream", 4096, (void *)(intptr_t)listener, 5, NULL);
    }
    xTaskCreate(status_task, "status", 4096, NULL, 6, NULL);
}
