using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Markup;

namespace PicoFaceAdapter.UI.Controls;

[ContentProperty(Name = nameof(Body))]
public sealed partial class ParamRow : UserControl
{
    public ParamRow()
    {
        InitializeComponent();
    }

    public string Header
    {
        get => HeaderText.Text;
        set => HeaderText.Text = value;
    }

    public object? Body
    {
        get => BodyHost.Content;
        set => BodyHost.Content = value;
    }

    public object? Trailing
    {
        get => TrailingHost.Content;
        set => TrailingHost.Content = value;
    }

    public bool SpanTrailing
    {
        get => Grid.GetColumnSpan(BodyHost) > 1;
        set => Grid.SetColumnSpan(BodyHost, value ? 2 : 1);
    }

    public bool WideTrailing
    {
        get => TrailingColumn.Width.IsAuto;
        set => TrailingColumn.Width = value ? GridLength.Auto : new GridLength(80);
    }
}
