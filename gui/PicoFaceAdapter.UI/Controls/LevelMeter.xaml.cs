using Microsoft.UI.Xaml.Controls;

namespace PicoFaceAdapter.UI.Controls;

public sealed partial class LevelMeter : UserControl
{
    bool _bipolar;

    public LevelMeter()
    {
        InitializeComponent();
    }

    public bool Bipolar
    {
        get => _bipolar;
        set
        {
            _bipolar = value;
            foreach (var bar in new[] { RawBar, TunedBar })
            {
                Grid.SetColumn(bar, value ? 1 : 0);
                Grid.SetColumnSpan(bar, value ? 1 : 2);
            }
        }
    }

    public void Set(float raw, float tuned)
    {
        RawScale.ScaleX = Fit(raw);
        TunedScale.ScaleX = Fit(tuned);
    }

    public void Clear()
    {
        RawScale.ScaleX = 0;
        TunedScale.ScaleX = 0;
    }

    double Fit(float v)
    {
        if (!float.IsFinite(v))
        {
            return 0;
        }
        return _bipolar ? Math.Clamp(v, -1f, 1f) : Math.Clamp(v, 0f, 1f);
    }
}
