using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;

namespace PicoFaceAdapter.UI.Controls;

public sealed partial class Segmented : UserControl
{
    readonly List<ToggleButton> _buttons = [];
    int _selectedIndex = -1;

    public Segmented()
    {
        InitializeComponent();
    }

    public event Action<Segmented, int>? SelectionChanged;

    public string Items
    {
        get => string.Join(",", _buttons.Select(b => b.Content as string));
        set
        {
            Host.Children.Clear();
            Host.ColumnDefinitions.Clear();
            _buttons.Clear();
            var labels = value.Split(',', StringSplitOptions.TrimEntries | StringSplitOptions.RemoveEmptyEntries);
            var style = (Style)Application.Current.Resources["SegmentToggleStyle"];
            for (var i = 0; i < labels.Length; i++)
            {
                Host.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                var index = i;
                var button = new ToggleButton { Content = labels[i], Style = style };
                AutomationProperties.SetPositionInSet(button, i + 1);
                AutomationProperties.SetSizeOfSet(button, labels.Length);
                button.Click += (_, _) => OnPicked(index);
                Grid.SetColumn(button, i);
                Host.Children.Add(button);
                _buttons.Add(button);
            }
            Sync();
        }
    }

    public int SelectedIndex
    {
        get => _selectedIndex;
        set
        {
            _selectedIndex = value;
            Sync();
        }
    }

    void OnPicked(int index)
    {
        var changed = index != _selectedIndex;
        _selectedIndex = index;
        Sync();
        if (changed)
        {
            SelectionChanged?.Invoke(this, index);
        }
    }

    void Sync()
    {
        for (var i = 0; i < _buttons.Count; i++)
        {
            _buttons[i].IsChecked = i == _selectedIndex;
        }
    }
}
