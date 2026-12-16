// Control only the default output. ScreenCaptureKit receives the mix before device mute.
#include <CoreAudio/CoreAudio.h>

static const AudioObjectPropertyAddress mute = {
    kAudioDevicePropertyMute, kAudioDevicePropertyScopeOutput, kAudioObjectPropertyElementMain
};

OSStatus ah_default_output(AudioDeviceID *device) {
    AudioObjectPropertyAddress prop = {
        kAudioHardwarePropertyDefaultOutputDevice, kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain
    };
    UInt32 size = sizeof(*device);
    return AudioObjectGetPropertyData(kAudioObjectSystemObject, &prop, 0, NULL, &size, device);
}

OSStatus ah_output_muted(AudioDeviceID device, UInt32 *value) {
    UInt32 size = sizeof(*value);
    return AudioObjectGetPropertyData(device, &mute, 0, NULL, &size, value);
}

OSStatus ah_set_output_mute(AudioDeviceID device, UInt32 value) {
    return AudioObjectSetPropertyData(device, &mute, 0, NULL, sizeof(value), &value);
}
