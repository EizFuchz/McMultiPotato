cmake_minimum_required(VERSION 3.22)

# The project's main sdkconfig supplies the Wi-Fi details; this folder's defaults override the rest.
set(SDKCONFIG_DEFAULTS "${CMAKE_CURRENT_LIST_DIR}/../../../sdkconfig;${CMAKE_CURRENT_LIST_DIR}/sdkconfig.defaults")
include($ENV{IDF_PATH}/tools/cmake/project.cmake)
project(wifi_bench_idf)
