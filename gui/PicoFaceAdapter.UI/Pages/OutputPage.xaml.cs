using System.Globalization;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Data;
using PicoFaceAdapter.Ipc.Proto;
using PicoFaceAdapter.UI.Core;

namespace PicoFaceAdapter.UI.Pages;

public sealed class OscParamEntry(MatchedOscParamInfo info)
{
    public string Name { get; } = info.UeName;
    public string Prefix { get; } = info.OscPrefix;
    public bool IsBool { get; } = info.IsBinaryBool;
    public string Kind { get; } = info.IsBinaryBool
        ? $"Bool · {info.BitWidth}{(info.HasNegative ? " ±" : string.Empty)}"
        : string.Empty;
}

public sealed class OscParamGroup(string key, IEnumerable<OscParamEntry> items) : List<OscParamEntry>(items)
{
    public string Key { get; } = key;
}

public sealed partial class OutputPage : Page
{
    readonly CoreSession _session = CoreSession.Current;
    readonly SettingsEditor _settings;
    readonly DispatcherQueueTimer _diagTimer;
    List<OscParamEntry> _params = [];
    string _paramsSignature = string.Empty;
    bool _syncing;
    bool _polling;

    public OutputPage()
    {
        InitializeComponent();
        _settings = new SettingsEditor(_session, DispatcherQueue);
        _diagTimer = DispatcherQueue.CreateTimer();
        _diagTimer.Interval = TimeSpan.FromSeconds(1);
        _diagTimer.Tick += (_, _) => _ = PollAsync();

        AutoSwitch.Toggled += (_, _) => Edit(s => s.OscAutoDiscover = AutoSwitch.IsOn);
        RateSlider.ValueChanged += (_, v) => Edit(s => s.OscSendRateHz = (uint)Math.Round(v));
        BinarySwitch.Toggled += (_, _) => Edit(s => s.OscBinaryBoolEnabled = BinarySwitch.IsOn);
        NativeEyeSwitch.Toggled += (_, _) => Edit(s => s.EmitVrcNativeEyeOsc = NativeEyeSwitch.IsOn);
        HostBox.LostFocus += (_, _) => CommitHost();
        HostBox.KeyDown += (_, e) =>
        {
            if (e.Key == Windows.System.VirtualKey.Enter)
            {
                CommitHost();
            }
        };
        PortBox.ValueChanged += (_, e) =>
        {
            if (double.IsFinite(e.NewValue))
            {
                Edit(s => s.OscManualPort = (uint)Math.Clamp(Math.Round(e.NewValue), 1, 65535));
            }
        };
        SetKindLabels();
        KindSeg.SelectedIndex = 0;
        KindSeg.SelectionChanged += (_, _) => ApplyFilter();
        SearchBox.TextChanged += (_, _) => ApplyFilter();

        Loaded += OnLoaded;
        Unloaded += OnUnloaded;
        SizeChanged += (_, e) => Reflow(e.NewSize.Width);
    }

    void OnLoaded(object sender, RoutedEventArgs e)
    {
        _session.SettingsChanged += RenderSettings;
        _session.StatusChanged += RenderStatus;
        _session.AvatarsChanged += RenderStatus;
        RenderSettings();
        RenderStatus();
        _diagTimer.Start();
        _ = PollAsync();
    }

    void OnUnloaded(object sender, RoutedEventArgs e)
    {
        _session.SettingsChanged -= RenderSettings;
        _session.StatusChanged -= RenderStatus;
        _session.AvatarsChanged -= RenderStatus;
        _diagTimer.Stop();
        _settings.Flush();
    }

    void Reflow(double width)
    {
        var narrow = width < 1000;
        Grid.SetColumn(ParamsCard, narrow ? 0 : 1);
        Grid.SetRow(ParamsCard, narrow ? 1 : 0);
        ParamsCard.Height = narrow ? 480 : double.NaN;
        Columns.ColumnDefinitions[1].Width = narrow ? new GridLength(0) : new GridLength(6, GridUnitType.Star);
        Columns.ColumnSpacing = narrow ? 0 : 20;
        Columns.RowDefinitions[0].Height = narrow ? GridLength.Auto : new GridLength(1, GridUnitType.Star);
    }

    void Edit(Action<AppSettingsData> change)
    {
        if (_syncing)
        {
            return;
        }
        _settings.Edit(change);
    }

    void CommitHost()
    {
        var host = HostBox.Text.Trim();
        if (host != _session.Settings.OscManualHost)
        {
            Edit(s => s.OscManualHost = host);
        }
    }

    void RenderSettings()
    {
        _syncing = true;
        var s = _session.Settings;
        AutoSwitch.IsOn = s.OscAutoDiscover;
        ManualRow.Visibility = s.OscAutoDiscover ? Visibility.Collapsed : Visibility.Visible;
        if (HostBox.FocusState == FocusState.Unfocused && HostBox.Text != s.OscManualHost)
        {
            HostBox.Text = s.OscManualHost;
        }
        if (PortBox.FocusState == FocusState.Unfocused)
        {
            PortBox.Value = s.OscManualPort > 0 ? s.OscManualPort : double.NaN;
        }
        RateSlider.Value = s.OscSendRateHz;
        BinarySwitch.IsOn = s.OscBinaryBoolEnabled;
        NativeEyeSwitch.IsOn = s.EmitVrcNativeEyeOsc;
        _syncing = false;
        RenderStatus();
    }

    void RenderStatus()
    {
        var st = _session.Status;
        var searching = !st.VrchatConnected && _session.Settings.OscAutoDiscover;
        EndpointRing.IsActive = searching;
        EndpointRing.Visibility = searching ? Visibility.Visible : Visibility.Collapsed;
        EndpointDot.Visibility = searching ? Visibility.Collapsed : Visibility.Visible;
        EndpointDot.Style = (Style)Application.Current.Resources[st.VrchatConnected ? "DotSuccessStyle" : "DotStyle"];
        EndpointText.Text = string.IsNullOrEmpty(st.VrchatOscEndpoint) ? "—" : st.VrchatOscEndpoint;

        var avatarId = st.CurrentAvatarId;
        AvatarText.Text = string.IsNullOrEmpty(avatarId) ? "—" : _session.AvatarName(avatarId);
        TxText.Text = Labels.Hz(st.OscTxHz);
    }

    async Task PollAsync()
    {
        if (_polling || !_session.IsOnline)
        {
            return;
        }
        _polling = true;
        try
        {
            var resp = await _session.TryCallAsync(new Request { GetOscDiagnostics = new GetOscDiagnosticsReq() });
            if (resp?.OscDiagnostics != null)
            {
                RenderDiagnostics(resp.OscDiagnostics);
            }
        }
        finally
        {
            _polling = false;
        }
    }

    static string Count(ulong v) => v.ToString("N0", CultureInfo.InvariantCulture);

    void RenderDiagnostics(OscDiagnostics diag)
    {
        BundlesText.Text = Count(diag.BundlesSentTotal);
        MessagesText.Text = Count(diag.MessagesSentTotal);
        var signature = string.Join('\n', diag.MatchedParams.Select(p => $"{p.UeName}|{p.OscPrefix}|{p.IsBinaryBool}|{p.BitWidth}|{p.HasNegative}"));
        if (signature == _paramsSignature)
        {
            return;
        }
        _paramsSignature = signature;
        _params = diag.MatchedParams.Select(p => new OscParamEntry(p)).OrderBy(p => p.Name, StringComparer.Ordinal).ToList();
        SetKindLabels();
        ApplyFilter();
    }

    void SetKindLabels()
    {
        var floats = _params.Count(p => !p.IsBool);
        var bools = _params.Count - floats;
        var mixed = floats > 0 && bools > 0;
        var selected = mixed ? KindSeg.SelectedIndex : 0;
        KindSeg.Items = string.Create(CultureInfo.InvariantCulture, $"全部 {_params.Count},Float {floats},Bool {bools}");
        KindSeg.SelectedIndex = selected;
        KindSeg.Visibility = mixed ? Visibility.Visible : Visibility.Collapsed;
    }

    void ApplyFilter()
    {
        var kind = KindSeg.SelectedIndex;
        var query = SearchBox.Text?.Trim() ?? string.Empty;
        var groups = _params
            .Where(p => kind <= 0 || (kind == 2) == p.IsBool)
            .Where(p => query.Length == 0
                || p.Name.Contains(query, StringComparison.OrdinalIgnoreCase)
                || p.Prefix.Contains(query, StringComparison.OrdinalIgnoreCase))
            .GroupBy(p => p.Prefix)
            .OrderBy(g => g.Key, StringComparer.Ordinal)
            .Select(g => new OscParamGroup(g.Key, g))
            .ToList();
        ParamList.ItemsSource = new CollectionViewSource { IsSourceGrouped = true, Source = groups }.View;
        EmptyIcon.Visibility = groups.Count == 0 ? Visibility.Visible : Visibility.Collapsed;
    }
}
