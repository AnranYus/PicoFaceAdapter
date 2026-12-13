using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Windows.Foundation;

namespace PicoFaceAdapter.UI.Controls;

public sealed partial class TraceChart : UserControl
{
    const int Capacity = 120;
    const double Pad = 4;

    readonly float[] _raw = new float[Capacity];
    readonly float[] _tuned = new float[Capacity];
    int _count;
    int _head;
    bool _bipolar;

    public TraceChart()
    {
        InitializeComponent();
    }

    public void Clear()
    {
        _count = 0;
        _head = 0;
        RawLine.Points = new PointCollection();
        TunedLine.Points = new PointCollection();
    }

    public void Push(float raw, float tuned, bool bipolar)
    {
        if (bipolar != _bipolar)
        {
            _bipolar = bipolar;
            _count = 0;
            _head = 0;
        }
        _raw[_head] = raw;
        _tuned[_head] = tuned;
        _head = (_head + 1) % Capacity;
        _count = Math.Min(_count + 1, Capacity);
        RawLine.Points = Build(_raw);
        TunedLine.Points = Build(_tuned);
    }

    PointCollection Build(float[] values)
    {
        var points = new PointCollection();
        var w = Math.Max(1, ActualWidth - 2 * Pad);
        var h = Math.Max(1, ActualHeight - 2 * Pad);
        var start = (_head - _count + Capacity) % Capacity;
        for (var i = 0; i < _count; i++)
        {
            var v = values[(start + i) % Capacity];
            var t = _bipolar ? (Math.Clamp(v, -1f, 1f) + 1) / 2 : Math.Clamp(v, 0f, 1f);
            points.Add(new Point(Pad + w * (Capacity - _count + i) / (Capacity - 1), Pad + h * (1 - t)));
        }
        return points;
    }
}
