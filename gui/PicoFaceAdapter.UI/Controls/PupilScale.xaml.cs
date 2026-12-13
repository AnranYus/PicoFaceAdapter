using System.Globalization;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace PicoFaceAdapter.UI.Controls;

public sealed partial class PupilScale : UserControl
{
    public const double MinMm = 1.5;
    public const double MaxMm = 8.0;

    double? _bandLo;
    double? _bandHi;
    double? _left;
    double? _right;

    public PupilScale()
    {
        InitializeComponent();
        MinText.Text = MinMm.ToString("0.0", CultureInfo.InvariantCulture);
        MaxText.Text = MaxMm.ToString("0.0", CultureInfo.InvariantCulture) + " mm";
        SizeChanged += (_, _) => Render();
    }

    public void Set(double? bandLo, double? bandHi, double? left, double? right)
    {
        _bandLo = bandLo;
        _bandHi = bandHi;
        _left = left;
        _right = right;
        Render();
    }

    double X(double mm) => Math.Clamp((mm - MinMm) / (MaxMm - MinMm), 0, 1) * ActualWidth;

    void Render()
    {
        var w = ActualWidth;
        if (w <= 0)
        {
            return;
        }
        Track.Width = w;
        if (_bandLo is double lo && _bandHi is double hi && hi > lo)
        {
            Band.Visibility = Visibility.Visible;
            Canvas.SetLeft(Band, X(lo));
            Band.Width = Math.Max(10, X(hi) - X(lo));
        }
        else
        {
            Band.Visibility = Visibility.Collapsed;
        }
        Place(MarkL, MarkLShift, _left);
        Place(MarkR, MarkRShift, _right);
    }

    void Place(FrameworkElement mark, Microsoft.UI.Xaml.Media.TranslateTransform shift, double? mm)
    {
        if (mm is double v && double.IsFinite(v) && v > 0)
        {
            mark.Visibility = Visibility.Visible;
            shift.X = X(v) - 1;
        }
        else
        {
            mark.Visibility = Visibility.Collapsed;
        }
    }
}
