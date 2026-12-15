#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <SystemMediaTransportControlsInterop.h>
#include <winrt/Windows.Foundation.h>
#include <winrt/Windows.Media.h>
#include <winrt/Windows.Storage.h>
#include <winrt/Windows.Storage.Streams.h>
#include <iostream>
#include <mutex>
#include <string>

using namespace winrt;
using namespace Windows::Foundation;
using namespace Windows::Media;
using namespace Windows::Storage;
using namespace Windows::Storage::Streams;

std::mutex outputMutex;

void emit(const char* message) {
    const std::lock_guard<std::mutex> guard(outputMutex);
    std::cout << message << std::endl;
}

int main() {
    try {
        init_apartment(apartment_type::multi_threaded);
        HWND window = CreateWindowExW(0, L"Static", L"YTM Desk Next", WS_OVERLAPPED,
                                      0, 0, 0, 0, nullptr, nullptr, GetModuleHandleW(nullptr), nullptr);
        if (!window) return 1;
        auto interop = get_activation_factory<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>();
        SystemMediaTransportControls controls{nullptr};
        check_hresult(interop->GetForWindow(window, guid_of<SystemMediaTransportControls>(), put_abi(controls)));
        controls.IsPlayEnabled(true);
        controls.IsPauseEnabled(true);
        controls.IsNextEnabled(true);
        controls.IsPreviousEnabled(true);
        controls.IsStopEnabled(true);
        auto subscription = controls.ButtonPressed([](const auto&, SystemMediaTransportControlsButtonPressedEventArgs event) {
            switch (event.Button()) {
                case SystemMediaTransportControlsButton::Play: emit("play"); break;
                case SystemMediaTransportControlsButton::Pause: emit("pause"); break;
                case SystemMediaTransportControlsButton::Next: emit("next"); break;
                case SystemMediaTransportControlsButton::Previous: emit("previous"); break;
                case SystemMediaTransportControlsButton::Stop: emit("stop"); break;
                default: break;
            }
        });
        emit("ready");
        std::string line;
        std::string lastThumb;
        while (std::getline(std::cin, line)) {
            if (!line.empty() && line.back() == '\r') line.pop_back();
            const auto first = line.find('\t');
            const auto second = first == std::string::npos ? first : line.find('\t', first + 1);
            if (second == std::string::npos) continue;
            const auto third = line.find('\t', second + 1);
            const auto mode = line.substr(0, first);
            if (mode == "closed") {
                lastThumb.clear();
                controls.IsEnabled(false);
                continue;
            }
            const auto title = line.substr(first + 1, second - first - 1);
            const auto artist = third == std::string::npos
                ? line.substr(second + 1)
                : line.substr(second + 1, third - second - 1);
            const auto thumb = third == std::string::npos ? std::string() : line.substr(third + 1);
            auto updater = controls.DisplayUpdater();
            updater.Type(MediaPlaybackType::Music);
            updater.MusicProperties().Title(to_hstring(title));
            updater.MusicProperties().Artist(to_hstring(artist));
            if (thumb != lastThumb) {
                if (thumb.empty()) {
                    updater.Thumbnail(nullptr);
                    lastThumb.clear();
                } else {
                    try {
                        if (thumb.rfind("http://", 0) == 0 || thumb.rfind("https://", 0) == 0) {
                            updater.Thumbnail(RandomAccessStreamReference::CreateFromUri(Uri(to_hstring(thumb))));
                        } else {
                            auto file = StorageFile::GetFileFromPathAsync(to_hstring(thumb)).get();
                            updater.Thumbnail(RandomAccessStreamReference::CreateFromFile(file));
                        }
                        lastThumb = thumb;
                    } catch (...) {
                        // Keep previous or empty thumbnail if load fails
                    }
                }
            }
            updater.Update();
            controls.PlaybackStatus(mode == "playing" ? MediaPlaybackStatus::Playing : MediaPlaybackStatus::Paused);
            controls.IsEnabled(true);
        }
        controls.IsEnabled(false);
        controls.ButtonPressed(subscription);
        DestroyWindow(window);
    } catch (...) {
        emit("unavailable");
        return 1;
    }
    return 0;
}

