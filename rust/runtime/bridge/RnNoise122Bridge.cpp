#include <algorithm>
#include <memory>

#include "common/RnNoiseCommonPlugin.h"

namespace {
constexpr size_t frameSize = RnNoiseCommonPlugin::k_denoiseBlockSize;
constexpr float vadThreshold = 0.85f;
constexpr uint32_t vadGraceBlocks = 20;
constexpr uint32_t retroactiveVadBlocks = 0;
constexpr float dryMix = 0.0f;
}

extern "C" __declspec(dllexport) void* __cdecl mn_rnnoise122_create() noexcept
{
    try {
        std::unique_ptr<RnNoiseCommonPlugin> plugin(new RnNoiseCommonPlugin(1));
        plugin->init();
        return plugin.release();
    } catch (...) {
        return nullptr;
    }
}

extern "C" __declspec(dllexport) int __cdecl mn_rnnoise122_process(
    void* state, const float* input, float* output) noexcept
{
    if (output == nullptr) return 0;
    if (state != nullptr && input != nullptr) {
        const float* inputs[] = {input};
        float* outputs[] = {output};
        try {
            auto* plugin = static_cast<RnNoiseCommonPlugin*>(state);
            plugin->process(inputs, outputs, frameSize, vadThreshold, vadGraceBlocks,
                retroactiveVadBlocks, dryMix);
            return 1;
        } catch (...) {
        }
    }
    std::fill_n(output, frameSize, 0.0f);
    return 0;
}

extern "C" __declspec(dllexport) void __cdecl mn_rnnoise122_destroy(void* state) noexcept
{
    delete static_cast<RnNoiseCommonPlugin*>(state);
}

extern "C" __declspec(dllexport) int __cdecl mn_rnnoise122_latency(void* state) noexcept
{
    return state == nullptr ? 0 : RnNoiseCommonPlugin::getLatencySamples(retroactiveVadBlocks);
}
