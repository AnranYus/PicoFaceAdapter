using PicoFaceAdapter.Ipc.Proto;

namespace PicoFaceAdapter.UI.Core;

public static class Tuning
{
    public static TuningLayer Fallback() => new()
    {
        OverrideEnabled = true,
        Deadzone = 0.01f,
        Gain = 1f,
        Offset = 0f,
        ClampMin = -1f,
        ClampMax = 1f,
        Curve = new CurveConfig { CurveType = CurveType.CurveLinear, Gamma = 1f, SStrength = 0.5f },
        Smoothing = new OneEuroConfig { Enabled = true, MinCutoff = 1.8f, Beta = 0.08f, DCutoff = 1f },
    };

    public static TuningLayer Normalized(TuningLayer layer)
    {
        var copy = layer.Clone();
        copy.Curve ??= new CurveConfig { CurveType = CurveType.CurveLinear, Gamma = 1f, SStrength = 0.5f };
        copy.Smoothing ??= new OneEuroConfig { Enabled = true, MinCutoff = 1.8f, Beta = 0.08f, DCutoff = 1f };
        if (copy.Smoothing.DCutoff <= 0)
        {
            copy.Smoothing.DCutoff = 1f;
        }
        return copy;
    }

    public static TuningLayer? RegionLayer(ProfileData profile, FaceRegion region) =>
        profile.RegionTunings.FirstOrDefault(e => e.Region == region && e.Layer is { OverrideEnabled: true })?.Layer;

    public static TuningLayer? ChannelLayer(ProfileData profile, uint channelId) =>
        profile.ChannelTunings.FirstOrDefault(e => e.ChannelId == channelId && e.Layer is { OverrideEnabled: true })?.Layer;
}
