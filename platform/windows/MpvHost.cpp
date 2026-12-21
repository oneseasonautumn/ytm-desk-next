#define NOMINMAX
#include <windows.h>
#include "mpv/client.h"

#include <algorithm>
#include <array>
#include <atomic>
#include <chrono>
#include <cmath>
#include <filesystem>
#include <iostream>
#include <locale>
#include <memory>
#include <mutex>
#include <sstream>
#include <string>
#include <thread>
#include <vector>

namespace {
struct Mpv {
    HMODULE dll = nullptr;
    mpv_handle* handle = nullptr;
    decltype(&mpv_create) create = nullptr;
    decltype(&mpv_initialize) initialize = nullptr;
    decltype(&mpv_terminate_destroy) destroy = nullptr;
    decltype(&mpv_set_option_string) option = nullptr;
    decltype(&mpv_set_property_string) property = nullptr;
    decltype(&mpv_get_property) get = nullptr;
    decltype(&mpv_command) command = nullptr;
    decltype(&mpv_wait_event) wait = nullptr;

    template<typename T>
    bool load(T& target, const char* name) {
        target = reinterpret_cast<T>(GetProcAddress(dll, name));
        return target != nullptr;
    }

    bool open() {
        std::wstring path(32768, L'\0');
        const auto length = GetModuleFileNameW(nullptr, path.data(), static_cast<DWORD>(path.size()));
        if (!length || length >= path.size()) return false;
        path.resize(length);
        auto library = std::filesystem::path(path).parent_path() / L"libmpv-2.dll";
        dll = LoadLibraryExW(library.c_str(), nullptr, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32);
        if (!dll || !load(create, "mpv_create") || !load(initialize, "mpv_initialize")
            || !load(destroy, "mpv_terminate_destroy") || !load(option, "mpv_set_option_string")
            || !load(property, "mpv_set_property_string") || !load(get, "mpv_get_property")
            || !load(command, "mpv_command") || !load(wait, "mpv_wait_event")) return false;
        handle = create();
        return handle != nullptr;
    }

    ~Mpv() {
        if (handle) destroy(handle);
        if (dll) FreeLibrary(dll);
    }
};

struct Commands {
    std::mutex mutex;
    std::vector<std::string> pending;
    std::atomic<bool> closed{false};
};

int fail(const char* operation, int code) {
    std::cout << "error\t" << operation << '\t' << code << '\n' << std::flush;
    return 1;
}

struct AudioFilters {
    std::string equalizer;
    int reverb = 0;
    int vocal_removal = 0;
    int loudness = 0;
    int silence_trim = 0;

    void apply(Mpv& mpv) const {
        std::string content = equalizer;
        if (reverb) {
            if (!content.empty()) content += ',';
            content += reverb == 1 ? "aecho=0.92:0.90:30|55:0.12|0.07" :
                "aecho=0.90:0.86:50|95|140:0.16|0.12|0.08";
        }
        if (vocal_removal) {
            if (!content.empty()) content += ',';
            content += "stereotools=softclip=1:mlev=0.015625:slev=1.15";
        }
        if (loudness) {
            if (!content.empty()) content += ',';
            content += "loudnorm=I=-" + std::to_string(loudness) + ":TP=-1.5:LRA=11";
        }
        if (silence_trim) {
            if (!content.empty()) content += ',';
            content += "silenceremove=start_periods=1:start_duration=0.04:start_threshold=-52dB:detection=peak";
        }
        const auto filter = content.empty() ? std::string{} : "lavfi=[" + content + "]";
        mpv.property(mpv.handle, "af", filter.c_str());
    }

    void update_equalizer(Mpv& mpv, std::istringstream& args) {
        constexpr std::array<double, 10> frequencies{31.25,62.5,125,250,500,1000,2000,4000,8000,16000};
        int enabled = 0, headroom = 0;
        double preamp = 0, balance = 0;
        std::array<double, frequencies.size()> gains{};
        args.imbue(std::locale::classic());
        args >> enabled >> preamp;
        for (auto& gain : gains) args >> gain;
        if (!(args >> balance >> headroom)) return;
        if (!enabled) {
            if (equalizer.empty()) return;
            equalizer.clear();
            apply(mpv);
            return;
        }
        if (headroom) {
            double boost = 0;
            for (auto gain : gains) boost += std::max(0.0, gain);
            preamp = std::min(preamp, -boost);
        }
        double rate = 0;
        mpv.get(mpv.handle, "audio-params/samplerate", MPV_FORMAT_DOUBLE, &rate);
        std::ostringstream filter;
        filter.imbue(std::locale::classic());
        filter << "volume=" << preamp << "dB";
        for (size_t i = 0; i < gains.size(); ++i) {
            if (gains[i] && (rate <= 0 || frequencies[i] < rate * 0.5))
                filter << ",equalizer=f=" << frequencies[i] << ":t=q:w=1.15:g=" << gains[i];
        }
        if (balance) filter << ",stereotools=balance_out=" << balance;
        equalizer = filter.str();
        apply(mpv);
    }

    int update_effects(Mpv& mpv, std::istringstream& args) {
        std::string speed;
        int semitones = 0, mode = 0;
        if (!(args >> speed >> semitones >> mode) || semitones < -12 || semitones > 12 || mode < 0 || mode > 2)
            return MPV_ERROR_INVALID_PARAMETER;
        int vocal = 0, norm = 0, trim = 0;
        if (args >> vocal) {
            vocal = vocal ? 1 : 0;
            if (args >> norm) {
                norm = (norm == 16 || norm == 18) ? norm : (norm ? 14 : 0);
                if (args >> trim) trim = trim ? 1 : 0;
            }
        }
        const auto result = mpv.property(mpv.handle, "speed", speed.c_str());
        if (result < 0) return result;
        std::ostringstream pitch;
        pitch.imbue(std::locale::classic());
        pitch << std::pow(2.0, semitones / 12.0);
        const auto pitch_result = mpv.property(mpv.handle, "pitch", pitch.str().c_str());
        if (pitch_result < 0 && semitones) return pitch_result;
        if (reverb != mode || vocal_removal != vocal || loudness != norm || silence_trim != trim) {
            reverb = mode;
            vocal_removal = vocal;
            loudness = norm;
            silence_trim = trim;
            apply(mpv);
        }
        return 0;
    }
};

int run(bool prepare) {
    std::string initial;
    if (!std::getline(std::cin, initial)) return 0;
    const auto first = initial.find('\t');
    const auto second = first == std::string::npos ? first : initial.find('\t', first + 1);
    if (second == std::string::npos) return fail("mpv-input", 0);
    const auto start = std::stoull(initial.substr(0, first));
    const auto volume = initial.substr(first + 1, second - first - 1);
    const auto source = initial.substr(second + 1);

    Mpv mpv;
    if (!mpv.open()) return fail("mpv-library", static_cast<int>(GetLastError()));
    for (const auto& [key, value] : std::initializer_list<std::pair<const char*, const char*>>{
        {"config","no"}, {"load-scripts","no"}, {"ytdl","no"}, {"terminal","no"},
        {"input-default-bindings","no"}, {"vid","no"}, {"idle","yes"},
        {"tls-verify","yes"}, {"network-timeout","12"},
        {"stream-lavf-o","reconnect=1,reconnect_streamed=1,reconnect_delay_max=5"},
        {"ao","wasapi"}}) {
        const auto result = mpv.option(mpv.handle, key, value);
        if (result < 0) return fail("mpv-option", result);
    }
    mpv.option(mpv.handle, "volume", volume.c_str());
    if (prepare) {
        mpv.option(mpv.handle, "pause", "yes");
        mpv.option(mpv.handle, "cache-secs", "8");
        mpv.option(mpv.handle, "demuxer-max-bytes", "2MiB");
    } else {
        mpv.option(mpv.handle, "cache-secs", "30");
    }
    if (start) mpv.option(mpv.handle, "start", std::to_string(start / 1000.0).c_str());
    if (const auto result = mpv.initialize(mpv.handle); result < 0) return fail("mpv-init", result);

    auto input = std::make_shared<Commands>();
    std::thread([input] {
        std::string line;
        while (std::getline(std::cin, line)) {
            std::lock_guard lock(input->mutex);
            if (input->pending.size() < 256) input->pending.push_back(line);
        }
        input->closed = true;
    }).detach();

    const char* load[] = {"loadfile", source.c_str(), "replace", nullptr};
    if (const auto result = mpv.command(mpv.handle, load); result < 0) return fail("mpv-load", result);

    uint64_t current_token = 0;
    bool started = false;
    bool awaiting_start = false;
    bool announced_ready = false;
    bool idle_wait = false;
    AudioFilters filters;
    auto last = std::chrono::steady_clock::time_point{};
    auto emit_state = [&]() {
        double duration = 0, position = 0;
        int paused = 0, buffering = 0;
        if (!idle_wait) {
            mpv.get(mpv.handle, "duration", MPV_FORMAT_DOUBLE, &duration);
            mpv.get(mpv.handle, "time-pos", MPV_FORMAT_DOUBLE, &position);
            mpv.get(mpv.handle, "pause", MPV_FORMAT_FLAG, &paused);
            mpv.get(mpv.handle, "paused-for-cache", MPV_FORMAT_FLAG, &buffering);
        }
        const auto ms = [](double secs) { return std::isfinite(secs) && secs > 0 ? std::llround(secs * 1000) : 0; };
        std::cout << "state\t" << ms(duration) << '\t' << ms(position)
                  << '\t' << (!idle_wait && started && !paused && !buffering)
                  << '\t' << current_token << '\n' << std::flush;
        if (prepare && !announced_ready && !idle_wait && started && paused && !buffering) {
            std::cout << "prepared\t" << current_token << '\n' << std::flush;
            announced_ready = true;
        }
        last = std::chrono::steady_clock::now();
    };
    while (!input->closed) {
        const auto* event = mpv.wait(mpv.handle, 0.02);
        if (event->event_id == MPV_EVENT_START_FILE) {
            awaiting_start = false;
        } else if (event->event_id == MPV_EVENT_PLAYBACK_RESTART) {
            if (!awaiting_start) {
                started = true;
                idle_wait = false;
                emit_state();
            }
        } else if (event->event_id == MPV_EVENT_END_FILE) {
            const auto* data = static_cast<mpv_event_end_file*>(event->data);
            if (data && (data->reason == MPV_END_FILE_REASON_STOP || data->reason == MPV_END_FILE_REASON_REDIRECT)) {
                // Expected when replacing the current track via `load` command.
            } else if (!awaiting_start && data && data->reason == MPV_END_FILE_REASON_EOF && started) {
                std::cout << "end\t" << current_token << '\n' << std::flush;
                started = false;
                idle_wait = true;
                if (prepare) return 0;
            } else if (!awaiting_start) {
                std::cout << "error\tmpv-stream\t" << (data ? data->error : 0)
                          << '\t' << current_token << '\n' << std::flush;
                started = false;
                idle_wait = true;
                if (prepare) return 1;
            }
        } else if (event->event_id == MPV_EVENT_SHUTDOWN) {
            return 0;
        }

        std::vector<std::string> commands;
        {
            std::lock_guard lock(input->mutex);
            commands.swap(input->pending);
        }
        for (const auto& line : commands) {
            if (line.rfind("load\t", 0) == 0) {
                const auto p1 = line.find('\t', 5);
                const auto p2 = p1 == std::string::npos ? p1 : line.find('\t', p1 + 1);
                const auto p3 = p2 == std::string::npos ? p2 : line.find('\t', p2 + 1);
                if (p3 == std::string::npos) continue;
                current_token = std::stoull(line.substr(5, p1 - 5));
                const auto next_start = std::stoull(line.substr(p1 + 1, p2 - p1 - 1));
                const auto next_vol = line.substr(p2 + 1, p3 - p2 - 1);
                const auto next_src = line.substr(p3 + 1);
                started = false;
                awaiting_start = true;
                announced_ready = false;
                idle_wait = false;
                prepare = false;
                mpv.property(mpv.handle, "cache-secs", "120");
                mpv.property(mpv.handle, "demuxer-max-bytes", "32MiB");
                mpv.property(mpv.handle, "volume", next_vol.c_str());
                const auto start_str = next_start > 0 ? std::to_string(next_start / 1000.0) : std::string("none");
                mpv.property(mpv.handle, "start", start_str.c_str());
                mpv.property(mpv.handle, "pause", "no");
                const char* next_load[] = {"loadfile", next_src.c_str(), "replace", nullptr};
                if (const auto code = mpv.command(mpv.handle, next_load); code < 0) {
                    std::cout << "error\tmpv-load\t" << code << '\t' << current_token << '\n' << std::flush;
                    idle_wait = true;
                }
                continue;
            }
            if (line.rfind("device\t", 0) == 0) {
                const auto dev = line.substr(7);
                mpv.property(mpv.handle, "audio-device", dev.empty() ? "auto" : dev.c_str());
                continue;
            }
            std::istringstream args(line);
            std::string action, value;
            args >> action;
            if (action == "eq") filters.update_equalizer(mpv, args);
            else if (action == "effects") {
                if (const auto code = filters.update_effects(mpv, args); code < 0) return fail("mpv-effects", code);
            }
            else if (!(args >> value)) continue;
            else if (action == "exclusive") mpv.property(mpv.handle, "audio-exclusive", value == "1" ? "yes" : "no");
            else if (action == "pause") mpv.property(mpv.handle, "pause", value == "1" ? "yes" : "no");
            else if (action == "activate") {
                prepare = false;
                mpv.property(mpv.handle, "volume", value.c_str());
                mpv.property(mpv.handle, "cache-secs", "120");
                mpv.property(mpv.handle, "demuxer-max-bytes", "32MiB");
                mpv.property(mpv.handle, "pause", "no");
            }
            else if (action == "volume") mpv.property(mpv.handle, "volume", value.c_str());
            else if (action == "seek") {
                const auto seconds = std::to_string(std::stoull(value) / 1000.0);
                const char* seek[] = {"seek", seconds.c_str(), "absolute+exact", nullptr};
                mpv.command(mpv.handle, seek);
            }
        }
        const auto now = std::chrono::steady_clock::now();
        const auto interval = (!started && !idle_wait) ? std::chrono::milliseconds(40) : std::chrono::milliseconds(100);
        if (now - last >= interval) {
            emit_state();
        }
    }
    return 0;
}
}

int main(int argc, char** argv) {
    try { return run(argc == 2 && std::string(argv[1]) == "--prepare"); }
    catch (...) { return fail("mpv-command", 0); }
}
