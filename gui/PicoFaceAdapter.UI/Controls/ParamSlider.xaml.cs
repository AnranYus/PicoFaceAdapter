using System.Globalization;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;

namespace PicoFaceAdapter.UI.Controls;

public enum SliderScale
{
    Linear,
    Log,
    Square,
}

public sealed partial class ParamSlider : UserControl
{
    const double Positions = 1000;

    double _min;
    double _max = 1;
    double _step = 0.01;
    double _value;
    SliderScale _scale = SliderScale.Linear;
    bool _syncing;
    bool _inherited;

    public ParamSlider()
    {
        InitializeComponent();
        Render();
    }

    public event Action<ParamSlider, double>? ValueChanged;

    public string Header
    {
        get => HeaderText.Text;
        set
        {
            HeaderText.Text = value;
            AutomationProperties.SetName(Track, value);
        }
    }

    public string AccessibleName
    {
        get => AutomationProperties.GetName(Track);
        set => AutomationProperties.SetName(Track, value);
    }

    public double Minimum
    {
        get => _min;
        set
        {
            _min = value;
            Render();
        }
    }

    public double Maximum
    {
        get => _max;
        set
        {
            _max = value;
            Render();
        }
    }

    public double Step
    {
        get => _step;
        set
        {
            _step = value;
            Render();
        }
    }

    public SliderScale Mapping
    {
        get => _scale;
        set
        {
            _scale = value;
            Render();
        }
    }

    public string Format { get; set; } = "0.00";

    public string Unit { get; set; } = string.Empty;

    public bool Signed { get; set; }

    public string StartLabel
    {
        get => StartText.Text;
        set
        {
            StartText.Text = value;
            EndsRow.Visibility = Visibility.Visible;
        }
    }

    public string EndLabel
    {
        get => EndText.Text;
        set
        {
            EndText.Text = value;
            EndsRow.Visibility = Visibility.Visible;
        }
    }

    public bool IsInherited
    {
        get => _inherited;
        set
        {
            _inherited = value;
            ValueText.Style = (Style)Application.Current.Resources[value ? "ParamValueInheritedTextStyle" : "ParamValueTextStyle"];
        }
    }

    public double Value
    {
        get => _value;
        set
        {
            _value = value;
            Render();
        }
    }

    void Render()
    {
        _syncing = true;
        Track.Value = ToPosition(Math.Clamp(_value, Math.Min(_min, _max), Math.Max(_min, _max)));
        _syncing = false;
        ValueText.Text = FormatValue(_value);
    }

    string FormatValue(double v)
    {
        var text = v.ToString(Format, CultureInfo.InvariantCulture);
        if (Signed && v >= 0)
        {
            text = "+" + text;
        }
        return Unit.Length == 0 ? text : text + Unit;
    }

    double ToPosition(double v)
    {
        if (_max <= _min)
        {
            return 0;
        }
        var t = _scale switch
        {
            SliderScale.Log when _min > 0 => Math.Log(v / _min) / Math.Log(_max / _min),
            SliderScale.Square => Math.Sqrt(Math.Max(0, (v - _min) / (_max - _min))),
            _ => (v - _min) / (_max - _min),
        };
        return Math.Clamp(t, 0, 1) * Positions;
    }

    double FromPosition(double p)
    {
        var t = Math.Clamp(p / Positions, 0, 1);
        var v = _scale switch
        {
            SliderScale.Log when _min > 0 => _min * Math.Pow(_max / _min, t),
            SliderScale.Square => _min + t * t * (_max - _min),
            _ => _min + t * (_max - _min),
        };
        if (_step > 0)
        {
            v = Math.Round(v / _step) * _step;
        }
        return Math.Clamp(v, _min, _max);
    }

    void OnTrackChanged(object sender, RangeBaseValueChangedEventArgs e)
    {
        if (_syncing)
        {
            return;
        }
        var v = FromPosition(e.NewValue);
        if (Math.Abs(v - _value) < 1e-9)
        {
            return;
        }
        _value = v;
        ValueText.Text = FormatValue(v);
        ValueChanged?.Invoke(this, v);
    }
}
