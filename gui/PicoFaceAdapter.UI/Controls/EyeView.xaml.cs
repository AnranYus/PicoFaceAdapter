using System.Numerics;
using Microsoft.UI.Composition;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Hosting;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Animation;
using Windows.Foundation;

namespace PicoFaceAdapter.UI.Controls;

public sealed partial class EyeView : UserControl
{
    double _radius = 12;
    bool _on = true;
    bool _calibrating;
    CompositionRoundedRectangleGeometry? _clipGeometry;
    Storyboard? _ripple;

    public EyeView()
    {
        InitializeComponent();
        SizeChanged += (_, _) => Layout();
        Loaded += (_, _) => Layout();
        SetActive(false);
    }

    public double Radius
    {
        get => _radius;
        set
        {
            _radius = value;
            Box.CornerRadius = new CornerRadius(value);
            Frame.RadiusX = value;
            Frame.RadiusY = value;
            Layout();
        }
    }

    public double PupilScale { get; set; } = 7;

    public double DotRadius { get; set; } = 5;

    public double ReachX { get; set; } = 0.42;

    public double ReachY { get; set; } = 0.41;

    void Layout()
    {
        var w = ActualWidth;
        var h = ActualHeight;
        if (w <= 0 || h <= 0)
        {
            return;
        }
        foreach (var v in new[] { CrossV, CrossVHot })
        {
            v.Height = h;
            Canvas.SetLeft(v, Math.Floor(w / 2));
        }
        foreach (var hz in new[] { CrossH, CrossHHot })
        {
            hz.Width = w;
            Canvas.SetTop(hz, Math.Floor(h / 2));
        }
        LidTop.Width = w;
        LidTop.Height = h / 2;
        LidBottom.Width = w;
        LidBottom.Height = h / 2;
        Canvas.SetTop(LidBottom, h / 2);
        var ripple = Math.Min(w, h) * 0.8;
        Ripple.Width = ripple;
        Ripple.Height = ripple;
        Canvas.SetLeft(Ripple, (w - ripple) / 2);
        Canvas.SetTop(Ripple, (h - ripple) / 2);

        var visual = ElementCompositionPreview.GetElementVisual(Stage);
        var compositor = visual.Compositor;
        if (_clipGeometry == null)
        {
            _clipGeometry = compositor.CreateRoundedRectangleGeometry();
            visual.Clip = compositor.CreateGeometricClip(_clipGeometry);
        }
        _clipGeometry.Size = new Vector2((float)w, (float)h);
        _clipGeometry.CornerRadius = new Vector2((float)_radius, (float)_radius);
    }

    public void SetActive(bool on)
    {
        if (_on == on)
        {
            return;
        }
        _on = on;
        var visibility = on ? Visibility.Visible : Visibility.Collapsed;
        Pupil.Visibility = visibility;
        Dot.Visibility = visibility;
        DotFrozen.Visibility = visibility;
        LidTop.Visibility = visibility;
        LidBottom.Visibility = visibility;
        Frame.StrokeDashArray = on ? new DoubleCollection() : new DoubleCollection { 3, 3 };
    }

    public void SetCalibrating(bool calibrating)
    {
        _calibrating = calibrating;
        CrossVHot.Opacity = calibrating ? 1 : 0;
        CrossHHot.Opacity = calibrating ? 1 : 0;
    }

    public bool IsCalibrating => _calibrating;

    public void Update(float gazeX, float gazeY, float pupilMm, float openness, bool frozen)
    {
        var w = ActualWidth;
        var h = ActualHeight;
        if (!_on || w <= 0)
        {
            return;
        }
        var center = new Point(
            w / 2 + Math.Clamp(gazeX, -1f, 1f) * w * ReachX,
            h / 2 - Math.Clamp(gazeY, -1f, 1f) * h * ReachY);
        var pupil = float.IsFinite(pupilMm) && pupilMm > 0 ? pupilMm * PupilScale / 2 : 0;
        PupilGeo.Center = center;
        PupilGeo.RadiusX = pupil;
        PupilGeo.RadiusY = pupil;
        DotGeo.Center = center;
        DotGeo.RadiusX = DotRadius;
        DotGeo.RadiusY = DotRadius;
        DotFrozenGeo.Center = center;
        DotFrozenGeo.RadiusX = DotRadius;
        DotFrozenGeo.RadiusY = DotRadius;
        DotFrozen.Opacity = frozen ? 1 : 0;
        var closed = 1 - Math.Clamp(float.IsFinite(openness) ? openness : 1f, 0f, 1f);
        LidTopScale.ScaleY = closed;
        LidBottomScale.ScaleY = closed;
    }

    public void PlayRipple()
    {
        _ripple?.Stop();
        var board = new Storyboard();
        board.Children.Add(Animate(RippleScale, "ScaleX", 0.12, 1));
        board.Children.Add(Animate(RippleScale, "ScaleY", 0.12, 1));
        board.Children.Add(Animate(Ripple, "Opacity", 1, 0));
        _ripple = board;
        board.Begin();
    }

    static DoubleAnimation Animate(DependencyObject target, string property, double from, double to)
    {
        var animation = new DoubleAnimation
        {
            From = from,
            To = to,
            Duration = TimeSpan.FromMilliseconds(900),
            EasingFunction = new CubicEase { EasingMode = EasingMode.EaseOut },
        };
        Storyboard.SetTarget(animation, target);
        Storyboard.SetTargetProperty(animation, property);
        return animation;
    }
}
