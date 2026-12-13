namespace PicoFaceAdapter.UI.Core;

public static class Ue
{
    public static float Get(IList<float> values, string name)
    {
        var channel = CoreSession.Current.Channel(name);
        if (channel == null || channel.Id >= values.Count)
        {
            return 0f;
        }
        var v = values[(int)channel.Id];
        return float.IsFinite(v) ? v : 0f;
    }

    public static float At(IList<float> values, uint id)
    {
        if (id >= values.Count)
        {
            return 0f;
        }
        var v = values[(int)id];
        return float.IsFinite(v) ? v : 0f;
    }
}
