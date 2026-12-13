using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Windows.Foundation;
using Path = Microsoft.UI.Xaml.Shapes.Path;

namespace PicoFaceAdapter.UI.Controls;

public sealed partial class TransferCurvePlot : UserControl
{
    const double Pad = 6;
    const double CloudRadius = 2.5;

    bool _bipolar;
    float[] _xs = [];
    float[] _ys = [];
    double _deadzone;
    double _clampMin;
    double _clampMax = 1;
    readonly List<EllipseGeometry> _cloud = [];
    readonly LineGeometry _guideV = new();
    readonly LineGeometry _guideH = new();

    public TransferCurvePlot()
    {
        InitializeComponent();
        var guide = new GeometryGroup();
        guide.Children.Add(_guideV);
        guide.Children.Add(_guideH);
        Guide.Data = guide;
        SizeChanged += (_, _) => Redraw();
        ActualThemeChanged += (_, _) =>
        {
            foreach (var dot in Cloud.Children.OfType<Path>())
            {
                dot.Fill = Curve.Stroke;
            }
        };
        SetLive(null, null);
    }

    double Lo => _bipolar ? -1 : 0;

    double W => Math.Max(1, ActualWidth - 2 * Pad);

    double H => Math.Max(1, ActualHeight - 2 * Pad);

    double X(double v) => Pad + (Math.Clamp(v, Lo, 1) - Lo) / (1 - Lo) * W;

    double Y(double v) => Pad + H - (Math.Clamp(v, Lo, 1) - Lo) / (1 - Lo) * H;

    public void SetCurve(IReadOnlyList<float> xs, IReadOnlyList<float> ys, bool bipolar)
    {
        _bipolar = bipolar;
        _xs = xs.ToArray();
        _ys = ys.ToArray();
        Redraw();
    }

    public void SetMarks(double deadzone, double clampMin, double clampMax, bool bipolar)
    {
        _bipolar = bipolar;
        _deadzone = deadzone;
        _clampMin = clampMin;
        _clampMax = clampMax;
        Redraw();
    }

    void Redraw()
    {
        if (ActualWidth <= 0 || ActualHeight <= 0)
        {
            return;
        }
        var grid = new GeometryGroup();
        for (var i = 1; i < 4; i++)
        {
            var gx = Pad + W * i / 4;
            var gy = Pad + H * i / 4;
            grid.Children.Add(new LineGeometry { StartPoint = new Point(gx, Pad), EndPoint = new Point(gx, Pad + H) });
            grid.Children.Add(new LineGeometry { StartPoint = new Point(Pad, gy), EndPoint = new Point(Pad + W, gy) });
        }
        GridLines.Data = grid;
        Identity.Data = new LineGeometry { StartPoint = new Point(X(Lo), Y(Lo)), EndPoint = new Point(X(1), Y(1)) };

        var dzStart = _bipolar ? X(-_deadzone) : X(0);
        var dzEnd = X(_deadzone);
        Canvas.SetLeft(Deadzone, dzStart);
        Canvas.SetTop(Deadzone, Pad);
        Deadzone.Width = Math.Max(0, dzEnd - dzStart);
        Deadzone.Height = H;

        var clamps = new GeometryGroup();
        if (_clampMin > Lo + 1e-3)
        {
            clamps.Children.Add(new LineGeometry { StartPoint = new Point(Pad, Y(_clampMin)), EndPoint = new Point(Pad + W, Y(_clampMin)) });
        }
        if (_clampMax < 1 - 1e-3)
        {
            clamps.Children.Add(new LineGeometry { StartPoint = new Point(Pad, Y(_clampMax)), EndPoint = new Point(Pad + W, Y(_clampMax)) });
        }
        ClampLines.Data = clamps;

        var points = new PointCollection();
        for (var i = 0; i < Math.Min(_xs.Length, _ys.Length); i++)
        {
            points.Add(new Point(X(_xs[i]), Y(_ys[i])));
        }
        Curve.Points = points;
    }

    public void SetLive(double? input, double? output)
    {
        if (input is not double x || output is not double y || !double.IsFinite(x) || !double.IsFinite(y))
        {
            LiveDot.Visibility = Visibility.Collapsed;
            Guide.Visibility = Visibility.Collapsed;
            return;
        }
        LiveDot.Visibility = Visibility.Visible;
        Guide.Visibility = Visibility.Visible;
        var p = new Point(X(x), Y(y));
        LiveDotGeo.Center = p;
        _guideV.StartPoint = new Point(p.X, Pad + H);
        _guideV.EndPoint = p;
        _guideH.StartPoint = p;
        _guideH.EndPoint = new Point(Pad, p.Y);
    }

    public void SetCloud(IReadOnlyList<Point> samples)
    {
        while (_cloud.Count < samples.Count)
        {
            var geometry = new EllipseGeometry { RadiusX = CloudRadius, RadiusY = CloudRadius };
            var dot = new Path
            {
                Data = geometry,
                Fill = Curve.Stroke,
                Opacity = 0.55,
            };
            Cloud.Children.Add(dot);
            _cloud.Add(geometry);
        }
        for (var i = 0; i < _cloud.Count; i++)
        {
            var dot = (Path)Cloud.Children[i];
            if (i < samples.Count && double.IsFinite(samples[i].X) && double.IsFinite(samples[i].Y))
            {
                dot.Visibility = Visibility.Visible;
                _cloud[i].Center = new Point(X(samples[i].X), Y(samples[i].Y));
            }
            else
            {
                dot.Visibility = Visibility.Collapsed;
            }
        }
    }
}
