using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;
using PicoFaceAdapter.Ipc.Proto;
using PicoFaceAdapter.UI.Controls;
using PicoFaceAdapter.UI.Core;
using Windows.Foundation;
using Windows.Globalization.NumberFormatting;

namespace PicoFaceAdapter.UI.Pages;

public sealed partial class FacePage : Page
{
    readonly record struct Key(TuningScope Scope, FaceRegion Region, uint Channel)
    {
        public static Key Global => new(TuningScope.Global, FaceRegion.RegionEyes, 0);

        public static Key ForRegion(FaceRegion region) => new(TuningScope.Region, region, 0);

        public static Key ForChannel(ChannelDescriptor channel) => new(TuningScope.Channel, channel.Region, channel.Id);
    }

    sealed record Row(Key Key, ToggleButton Button, Ellipse Dot, LevelMeter? Meter, ChannelDescriptor? Channel);

    const int CurveSamples = 97;

    static Key s_selection = Key.Global;
    static readonly HashSet<FaceRegion> s_expanded = [];

    public static void Reveal(FaceRegion region)
    {
        s_selection = Key.ForRegion(region);
        s_expanded.Add(region);
    }

    readonly CoreSession _session = CoreSession.Current;
    readonly List<Row> _rows = [];
    readonly List<ChannelDescriptor> _cloudChannels = [];
    readonly List<Point> _cloudPoints = [];
    EditCommitter _committer;
    IDisposable? _telemetry;
    TelemetryFrame? _lastFrame;
    bool _frameDirty = true;
    TuningLayer _working = Tuning.Fallback();
    Key _source = Key.Global;
    bool _syncing;
    bool _linkSyncing;
    bool _curveBusy;
    bool _curveAgain;

    public FacePage()
    {
        InitializeComponent();
        _committer = NewCommitter();

        DeadzoneSlider.ValueChanged += (_, v) => Edit(l => l.Deadzone = (float)v);
        GammaSlider.ValueChanged += (_, v) => Edit(l => l.Curve.Gamma = (float)v);
        StrengthSlider.ValueChanged += (_, v) => Edit(l => l.Curve.SStrength = (float)v);
        GainSlider.ValueChanged += (_, v) => Edit(l => l.Gain = (float)v);
        OffsetSlider.ValueChanged += (_, v) => Edit(l => l.Offset = (float)v);
        CutoffSlider.ValueChanged += (_, v) => Edit(l => l.Smoothing.MinCutoff = (float)v);
        BetaSlider.ValueChanged += (_, v) => Edit(l => l.Smoothing.Beta = (float)v);
        CurveSeg.SelectionChanged += (_, i) => Edit(l => l.Curve.CurveType = (CurveType)i);
        SmoothSwitch.Toggled += (_, _) => Edit(l => l.Smoothing.Enabled = SmoothSwitch.IsOn);
        ClampMinBox.NumberFormatter = Formatter();
        ClampMaxBox.NumberFormatter = Formatter();
        ClampMinBox.ValueChanged += (_, e) =>
        {
            if (double.IsFinite(e.NewValue))
            {
                Edit(l =>
                {
                    l.ClampMin = (float)Math.Clamp(e.NewValue, -1, 1);
                    l.ClampMax = Math.Max(l.ClampMax, l.ClampMin);
                });
            }
        };
        ClampMaxBox.ValueChanged += (_, e) =>
        {
            if (double.IsFinite(e.NewValue))
            {
                Edit(l => l.ClampMax = (float)Math.Clamp(Math.Max(e.NewValue, l.ClampMin), -1, 1));
            }
        };

        Loaded += OnLoaded;
        Unloaded += OnUnloaded;
        SizeChanged += (_, e) => TreeColumn.Width = new GridLength(e.NewSize.Width < 1100 ? 272 : 320);
        EditorGrid.SizeChanged += (_, e) => ReflowEditor(e.NewSize.Width);
    }

    static DecimalFormatter Formatter() => new()
    {
        IntegerDigits = 1,
        FractionDigits = 2,
        NumberRounder = new IncrementNumberRounder { Increment = 0.01, RoundingAlgorithm = RoundingAlgorithm.RoundHalfUp },
    };

    EditCommitter NewCommitter()
    {
        var committer = new EditCommitter(_session, DispatcherQueue, TimeSpan.FromMilliseconds(400), true, r =>
        {
            if (r.ProfileData != null)
            {
                _session.ApplyProfileData(r.ProfileData);
            }
        });
        committer.Settled += SyncFromProfile;
        return committer;
    }

    void OnLoaded(object sender, RoutedEventArgs e)
    {
        _session.ProfileChanged += SyncFromProfile;
        _session.CatalogChanged += OnCatalogChanged;
        _telemetry = _session.DemandTelemetry();
        CompositionTarget.Rendering += OnRendering;
        if (s_selection.Scope != TuningScope.Global)
        {
            s_expanded.Add(s_selection.Region);
        }
        BuildTree();
        SyncFromProfile();
    }

    void OnUnloaded(object sender, RoutedEventArgs e)
    {
        _session.ProfileChanged -= SyncFromProfile;
        _session.CatalogChanged -= OnCatalogChanged;
        CompositionTarget.Rendering -= OnRendering;
        _telemetry?.Dispose();
        _telemetry = null;
        _committer.Flush();
    }

    void OnCatalogChanged()
    {
        BuildTree();
        SyncFromProfile();
    }

    void ReflowEditor(double width)
    {
        var narrow = width < 600;
        Grid.SetRow(ParamsPanel, narrow ? 1 : 0);
        Grid.SetColumn(ParamsPanel, narrow ? 0 : 1);
        Grid.SetColumnSpan(ParamsPanel, narrow ? 2 : 1);
    }

    ChannelDescriptor? ChannelOf(Key key) =>
        key.Scope == TuningScope.Channel ? _session.Channels.FirstOrDefault(c => c.Id == key.Channel) : null;

    bool SelectedBipolar => ChannelOf(s_selection)?.Bipolar ?? false;

    string Title(Key key) => key.Scope switch
    {
        TuningScope.Global => "全局",
        TuningScope.Region => Labels.Region(key.Region),
        _ => ChannelOf(key)?.Name ?? string.Empty,
    };

    (TuningLayer Layer, Key Source) Resolve(Key key, bool skipSelf)
    {
        var profile = _session.ActiveProfile!;
        var global = profile.GlobalTuning ?? Tuning.Fallback();
        if (key.Scope == TuningScope.Global)
        {
            return (global, Key.Global);
        }
        if (key.Scope == TuningScope.Channel && !skipSelf && Tuning.ChannelLayer(profile, key.Channel) is { } channel)
        {
            return (channel, key);
        }
        if (!(key.Scope == TuningScope.Region && skipSelf) && Tuning.RegionLayer(profile, key.Region) is { } region)
        {
            return (region, Key.ForRegion(key.Region));
        }
        return (global, Key.Global);
    }

    bool HasOwn(Key key)
    {
        var profile = _session.ActiveProfile;
        return profile != null && key.Scope switch
        {
            TuningScope.Region => Tuning.RegionLayer(profile, key.Region) != null,
            TuningScope.Channel => Tuning.ChannelLayer(profile, key.Channel) != null,
            _ => false,
        };
    }

    void BuildTree()
    {
        TreeHost.Children.Clear();
        _rows.Clear();
        AddRow(Key.Global, "全局", 12, true, null, null);
        foreach (var region in Labels.RegionOrder)
        {
            var channels = _session.Channels.Where(c => c.Region == region).ToList();
            if (channels.Count == 0)
            {
                continue;
            }
            var expanded = s_expanded.Contains(region);
            AddRow(Key.ForRegion(region), Labels.Region(region), 12, true, expanded, null);
            if (!expanded)
            {
                continue;
            }
            foreach (var channel in channels)
            {
                AddRow(Key.ForChannel(channel), channel.Name, 32, false, null, channel);
            }
        }
        _frameDirty = true;
    }

    void AddRow(Key key, string label, double indent, bool strong, bool? expanded, ChannelDescriptor? channel)
    {
        var grid = new Grid { ColumnSpacing = 8, Padding = new Thickness(indent, 0, 10, 0) };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

        if (expanded is bool open)
        {
            grid.Children.Add(new FontIcon
            {
                Glyph = open ? "" : "",
                Style = (Style)Application.Current.Resources["TreeChevronStyle"],
            });
        }
        var text = new TextBlock
        {
            Text = label,
            VerticalAlignment = VerticalAlignment.Center,
            TextTrimming = TextTrimming.CharacterEllipsis,
            FontWeight = strong ? Microsoft.UI.Text.FontWeights.SemiBold : Microsoft.UI.Text.FontWeights.Normal,
        };
        Grid.SetColumn(text, 1);
        grid.Children.Add(text);

        var dot = new Ellipse { Width = 6, Height = 6 };
        AutomationProperties.SetName(dot, "独立");
        Grid.SetColumn(dot, 2);
        grid.Children.Add(dot);

        LevelMeter? meter = null;
        if (channel != null)
        {
            meter = new LevelMeter { Width = 40, Bipolar = channel.Bipolar, VerticalAlignment = VerticalAlignment.Center };
            Grid.SetColumn(meter, 3);
            grid.Children.Add(meter);
        }

        var button = new ToggleButton
        {
            Style = (Style)Application.Current.Resources["TreeRowStyle"],
            Content = grid,
            IsChecked = key == s_selection,
        };
        AutomationProperties.SetName(button, label);
        button.Click += (_, _) => OnRowClicked(key);
        TreeHost.Children.Add(button);
        var row = new Row(key, button, dot, meter, channel);
        _rows.Add(row);
        SetRowDot(row, HasOwn(key));
    }

    static void SetRowDot(Row row, bool own)
    {
        row.Dot.Style = (Style)Application.Current.Resources[own ? "DotAccentStyle" : "DotHiddenStyle"];
        row.Dot.Width = 6;
        row.Dot.Height = 6;
    }

    void OnRowClicked(Key key)
    {
        if (key.Scope == TuningScope.Region)
        {
            var open = s_expanded.Contains(key.Region);
            if (!open)
            {
                s_expanded.Add(key.Region);
            }
            else if (s_selection == key)
            {
                s_expanded.Remove(key.Region);
            }
            Select(key, true);
            return;
        }
        Select(key, false);
    }

    void Select(Key key, bool rebuild)
    {
        if (key != s_selection && _committer.IsBusy)
        {
            _committer.Flush();
            _committer = NewCommitter();
        }
        s_selection = key;
        if (key.Scope == TuningScope.Channel && !s_expanded.Contains(key.Region))
        {
            s_expanded.Add(key.Region);
            rebuild = true;
        }
        if (rebuild)
        {
            BuildTree();
        }
        Trace.Clear();
        _frameDirty = true;
        SyncFromProfile();
        if (key.Scope != TuningScope.Channel)
        {
            Plot.SetLive(null, null);
        }
    }

    void SyncFromProfile()
    {
        var profile = _session.ActiveProfile;
        if (profile == null || _committer.IsBusy)
        {
            return;
        }
        var (layer, source) = Resolve(s_selection, false);
        _working = Tuning.Normalized(layer);
        _source = source;
        SyncLink(profile.SymmetryLinkEnabled);
        foreach (var row in _rows)
        {
            SetRowDot(row, HasOwn(row.Key));
        }
        RebuildCloud();
        RenderEditor();
        RequestCurve();
    }

    void RebuildCloud()
    {
        _cloudChannels.Clear();
        var profile = _session.ActiveProfile;
        if (profile == null || s_selection.Scope == TuningScope.Channel)
        {
            return;
        }
        foreach (var channel in _session.Channels)
        {
            if (channel.Bipolar || Tuning.ChannelLayer(profile, channel.Id) != null)
            {
                continue;
            }
            if (s_selection.Scope == TuningScope.Region && channel.Region != s_selection.Region)
            {
                continue;
            }
            if (s_selection.Scope == TuningScope.Global && Tuning.RegionLayer(profile, channel.Region) != null)
            {
                continue;
            }
            _cloudChannels.Add(channel);
        }
    }

    void RenderEditor()
    {
        _syncing = true;
        var key = s_selection;
        var isGlobal = key.Scope == TuningScope.Global;
        var own = isGlobal || _source == key;
        var inherited = !own;
        var layer = _working;

        TitleText.Text = Title(key);
        RenderCrumbs(key);

        var channel = ChannelOf(key);
        var pair = channel != null && channel.SymmetryPairId >= 0 && _session.ActiveProfile?.SymmetryLinkEnabled == true
            ? _session.Channels.FirstOrDefault(c => c.Id == (uint)channel.SymmetryPairId)
            : null;
        PairChip.Visibility = pair != null ? Visibility.Visible : Visibility.Collapsed;
        PairText.Text = pair?.Name ?? string.Empty;

        OverridePanel.Visibility = isGlobal ? Visibility.Collapsed : Visibility.Visible;
        OverrideSwitch.IsOn = own;
        OwnDot.Opacity = own ? 1 : 0;

        foreach (var slider in new[] { DeadzoneSlider, GammaSlider, StrengthSlider, GainSlider, OffsetSlider, CutoffSlider, BetaSlider })
        {
            slider.IsInherited = inherited;
        }
        DeadzoneSlider.Value = layer.Deadzone;
        CurveSeg.SelectedIndex = (int)layer.Curve.CurveType;
        GammaSlider.Value = layer.Curve.Gamma;
        GammaSlider.Visibility = layer.Curve.CurveType == CurveType.CurveGamma ? Visibility.Visible : Visibility.Collapsed;
        StrengthSlider.Value = layer.Curve.SStrength;
        StrengthSlider.Visibility = layer.Curve.CurveType == CurveType.CurveSCurve ? Visibility.Visible : Visibility.Collapsed;
        GainSlider.Value = layer.Gain;
        OffsetSlider.Value = layer.Offset;
        ClampMinBox.Value = Math.Round(layer.ClampMin, 2);
        ClampMaxBox.Value = Math.Round(layer.ClampMax, 2);
        SmoothSwitch.IsOn = layer.Smoothing.Enabled;
        CutoffSlider.Value = layer.Smoothing.MinCutoff;
        BetaSlider.Value = layer.Smoothing.Beta;
        var smoothing = layer.Smoothing.Enabled ? Visibility.Visible : Visibility.Collapsed;
        CutoffSlider.Visibility = smoothing;
        BetaSlider.Visibility = smoothing;

        Trace.Visibility = key.Scope == TuningScope.Channel ? Visibility.Visible : Visibility.Collapsed;
        Plot.SetMarks(layer.Deadzone, layer.ClampMin, layer.ClampMax, SelectedBipolar);

        foreach (var row in _rows)
        {
            row.Button.IsChecked = row.Key == key;
        }
        _syncing = false;
    }

    void RenderCrumbs(Key key)
    {
        Crumbs.Children.Clear();
        Crumbs.Visibility = key.Scope == TuningScope.Global ? Visibility.Collapsed : Visibility.Visible;
        var chain = new List<(string Label, Key Key)> { ("全局", Key.Global) };
        if (key.Scope != TuningScope.Global)
        {
            chain.Add((Labels.Region(key.Region), Key.ForRegion(key.Region)));
        }
        if (key.Scope == TuningScope.Channel)
        {
            chain.Add((Title(key), key));
        }
        for (var i = 0; i < chain.Count; i++)
        {
            if (i > 0)
            {
                Crumbs.Children.Add(new FontIcon { Glyph = "", Style = (Style)Application.Current.Resources["CrumbChevronStyle"] });
            }
            var (label, target) = chain[i];
            var isSource = target == _source || (target == key && key.Scope == TuningScope.Global);
            var dot = new Ellipse { Style = (Style)Application.Current.Resources[isSource ? "DotAccentStyle" : "DotHiddenStyle"], Width = 6, Height = 6 };
            var text = new TextBlock { Text = label, Style = (Style)Application.Current.Resources[isSource ? "CrumbSourceTextStyle" : "CrumbTextStyle"] };
            var content = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 5 };
            content.Children.Add(dot);
            content.Children.Add(text);
            var button = new Button { Content = content, Style = (Style)Application.Current.Resources["CrumbButtonStyle"] };
            AutomationProperties.SetName(button, label);
            button.Click += (_, _) => Select(target, false);
            Crumbs.Children.Add(button);
        }
    }

    void Edit(Action<TuningLayer> change)
    {
        if (_syncing || _session.ActiveProfile == null)
        {
            return;
        }
        var layer = Tuning.Normalized(_working);
        change(layer);
        layer.OverrideEnabled = true;
        _working = layer;
        _source = s_selection;
        var key = s_selection;
        var snapshot = layer.Clone();
        _committer.Push(persist => Patch(key, snapshot, persist));
        MarkOwn(key, true);
        RenderEditor();
        RequestCurve();
    }

    void OnOverrideToggled(object sender, RoutedEventArgs e)
    {
        if (_syncing || s_selection.Scope == TuningScope.Global || _session.ActiveProfile == null)
        {
            return;
        }
        if (OverrideSwitch.IsOn)
        {
            Edit(_ => { });
            return;
        }
        var key = s_selection;
        var cleared = Tuning.Normalized(_working);
        cleared.OverrideEnabled = false;
        _committer.Push(persist => Patch(key, cleared, persist));
        var (parent, source) = Resolve(key, true);
        _working = Tuning.Normalized(parent);
        _source = source;
        MarkOwn(key, false);
        RenderEditor();
        RequestCurve();
    }

    void MarkOwn(Key key, bool own)
    {
        var keys = new List<Key> { key };
        var channel = ChannelOf(key);
        if (channel != null && channel.SymmetryPairId >= 0 && _session.ActiveProfile?.SymmetryLinkEnabled == true
            && _session.Channels.FirstOrDefault(c => c.Id == (uint)channel.SymmetryPairId) is { } pair)
        {
            keys.Add(Key.ForChannel(pair));
        }
        foreach (var row in _rows.Where(r => keys.Contains(r.Key)))
        {
            SetRowDot(row, own);
        }
    }

    static Request Patch(Key key, TuningLayer layer, bool persist) => new()
    {
        PatchTuningLayer = new PatchTuningLayerReq
        {
            Scope = key.Scope,
            Region = key.Region,
            ChannelId = key.Channel,
            Layer = layer,
            PersistToDisk = persist,
        },
    };

    async void RequestCurve()
    {
        if (_curveBusy)
        {
            _curveAgain = true;
            return;
        }
        _curveBusy = true;
        try
        {
            do
            {
                _curveAgain = false;
                var bipolar = SelectedBipolar;
                var layer = _working.Clone();
                layer.OverrideEnabled = true;
                var resp = await _session.TryCallAsync(new Request
                {
                    PreviewTransferCurve = new PreviewTransferCurveReq { Layer = layer, Bipolar = bipolar, Samples = CurveSamples },
                });
                if (resp?.TransferCurve != null)
                {
                    Plot.SetCurve(resp.TransferCurve.Input, resp.TransferCurve.Output, bipolar);
                }
            }
            while (_curveAgain);
        }
        finally
        {
            _curveBusy = false;
        }
    }

    void OnRendering(object? sender, object e)
    {
        var frame = _session.Frame;
        if (!_frameDirty && ReferenceEquals(frame, _lastFrame))
        {
            return;
        }
        _frameDirty = false;
        _lastFrame = frame;
        var live = frame != null && frame.TunedUe.Count > 0;

        foreach (var row in _rows)
        {
            if (row.Meter == null || row.Channel == null)
            {
                continue;
            }
            if (live)
            {
                row.Meter.Set(Ue.At(frame!.RawUe, row.Channel.Id), Ue.At(frame.TunedUe, row.Channel.Id));
            }
            else
            {
                row.Meter.Clear();
            }
        }

        if (s_selection.Scope == TuningScope.Channel)
        {
            Plot.SetCloud([]);
            if (live)
            {
                var raw = Ue.At(frame!.RawUe, s_selection.Channel);
                var tuned = Ue.At(frame.TunedUe, s_selection.Channel);
                Plot.SetLive(raw, tuned);
                Trace.Push(raw, tuned, SelectedBipolar);
            }
            else
            {
                Plot.SetLive(null, null);
            }
            return;
        }

        _cloudPoints.Clear();
        if (live)
        {
            foreach (var channel in _cloudChannels)
            {
                _cloudPoints.Add(new Point(Ue.At(frame!.RawUe, channel.Id), Ue.At(frame.TunedUe, channel.Id)));
            }
        }
        Plot.SetCloud(_cloudPoints);
    }

    void SyncLink(bool enabled)
    {
        _linkSyncing = true;
        LinkSwitch.IsOn = enabled;
        _linkSyncing = false;
    }

    async void OnLinkToggled(object sender, RoutedEventArgs e)
    {
        var enable = LinkSwitch.IsOn;
        if (_linkSyncing || _session.ActiveProfile == null || enable == _session.ActiveProfile.SymmetryLinkEnabled)
        {
            return;
        }
        var resp = await _session.TryCallAsync(new Request
        {
            SetSymmetryLink = new SetSymmetryLinkReq { Enabled = enable, PersistToDisk = true },
        });
        if (resp?.ProfileData != null)
        {
            _session.ApplyProfileData(resp.ProfileData);
        }
        else
        {
            SyncLink(_session.ActiveProfile?.SymmetryLinkEnabled == true);
        }
    }
}
