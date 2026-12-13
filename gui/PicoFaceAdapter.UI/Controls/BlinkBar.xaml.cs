using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace PicoFaceAdapter.UI.Controls;

public sealed partial class BlinkBar : UserControl
{
    double _exit = 0.45;
    double _enter = 0.65;
    bool _enabled = true;

    public BlinkBar()
    {
        InitializeComponent();
        SizeChanged += (_, _) => Render();
    }

    public void SetThresholds(double exit, double enter, bool enabled)
    {
        _exit = exit;
        _enter = enter;
        _enabled = enabled;
        Render();
    }

    public void SetClosure(double closure)
    {
        FillScale.ScaleX = double.IsFinite(closure) ? Math.Clamp(closure, 0, 1) : 0;
    }

    void Render()
    {
        var w = ActualWidth;
        if (w <= 0)
        {
            return;
        }
        Track.Width = w;
        var visibility = _enabled ? Visibility.Visible : Visibility.Collapsed;
        Band.Visibility = visibility;
        ExitMark.Visibility = visibility;
        EnterMark.Visibility = visibility;
        var x0 = Math.Clamp(_exit, 0, 1) * w;
        var x1 = Math.Clamp(_enter, 0, 1) * w;
        Canvas.SetLeft(Band, x0);
        Band.Width = Math.Max(0, x1 - x0);
        Canvas.SetLeft(ExitMark, x0 - 1);
        Canvas.SetLeft(EnterMark, x1 - 1);
    }
}
