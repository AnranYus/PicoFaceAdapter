using System.Globalization;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;
using PicoFaceAdapter.Ipc.Proto;
using PicoFaceAdapter.UI.Controls;
using PicoFaceAdapter.UI.Core;

namespace PicoFaceAdapter.UI.Pages;

public sealed partial class OverviewPage : Page
{
    sealed record RegionRow(FaceRegion Region, uint[] Ids, LevelMeter Meter, TextBlock Coverage)
    {
        public bool Driven { get; set; } = true;
    }

    readonly CoreSession _session = CoreSession.Current;
    readonly List<RegionRow> _regions = [];
    IDisposable? _telemetry;
    TelemetryFrame? _lastFrame;
    bool _firstFrame = true;

    public OverviewPage()
    {
        InitializeComponent();
        Loaded += OnLoaded;
        Unloaded += OnUnloaded;
        SizeChanged += (_, e) => Reflow(e.NewSize.Width);
    }

    static Style S(string key) => (Style)Application.Current.Resources[key];

    void OnLoaded(object sender, RoutedEventArgs e)
    {
        _session.StatusChanged += UpdateStatus;
        _session.AvatarsChanged += UpdateStatus;
        _session.CatalogChanged += BuildRegions;
        _telemetry = _session.DemandTelemetry();
        CompositionTarget.Rendering += OnRendering;
        BuildRegions();
        UpdateStatus();
    }

    void OnUnloaded(object sender, RoutedEventArgs e)
    {
        _session.StatusChanged -= UpdateStatus;
        _session.AvatarsChanged -= UpdateStatus;
        _session.CatalogChanged -= BuildRegions;
        CompositionTarget.Rendering -= OnRendering;
        _telemetry?.Dispose();
        _telemetry = null;
    }

    void Reflow(double width)
    {
        var narrow = width < 860;
        Grid.SetColumn(EyeCard, narrow ? 0 : 1);
        Grid.SetRow(EyeCard, narrow ? 1 : 0);
        CardsGrid.ColumnDefinitions[1].Width = narrow ? new GridLength(0) : new GridLength(1, GridUnitType.Star);
        CardsGrid.ColumnSpacing = narrow ? 0 : 20;
    }

    void BuildRegions()
    {
        RegionList.Children.Clear();
        _regions.Clear();
        foreach (var region in Labels.RegionOrder)
        {
            var ids = _session.Channels.Where(c => c.Region == region).Select(c => c.Id).ToArray();
            if (ids.Length == 0)
            {
                continue;
            }
            var grid = new Grid { ColumnSpacing = 16 };
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(40) });
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(44) });

            var label = Labels.Region(region);
            grid.Children.Add(new TextBlock { Text = label, VerticalAlignment = VerticalAlignment.Center });
            var meter = new LevelMeter { Height = 6, VerticalAlignment = VerticalAlignment.Center };
            Grid.SetColumn(meter, 1);
            grid.Children.Add(meter);
            var coverage = new TextBlock { Style = S("CoverageTextStyle") };
            Grid.SetColumn(coverage, 2);
            grid.Children.Add(coverage);

            var button = new Button { Style = S("RegionRowButtonStyle"), Content = grid };
            AutomationProperties.SetName(button, label);
            button.Click += (_, _) =>
            {
                FacePage.Reveal(region);
                App.Window?.NavigateTo("face");
            };
            RegionList.Children.Add(button);
            _regions.Add(new RegionRow(region, ids, meter, coverage));
        }
        _firstFrame = true;
        UpdateCoverage();
    }

    static void Dot(Ellipse dot, string style) => dot.Style = S(style);

    void UpdateStatus()
    {
        var s = _session.Status;
        UdpAlert.IsOpen = s.PicoUdpError.Length > 0;

        Dot(FaceDot, s.PicoUdpActive ? "DotSuccessStyle" : s.PicoUdpError.Length > 0 ? "DotCriticalStyle" : "DotStyle");
        FaceRate.Text = s.PicoUdpActive ? Labels.Hz(s.PicoUdpHz) : "—";

        var driverMissing = s.DriverStatus != null && !s.DriverStatus.InstalledInOpenvr;
        InstallDriverButton.Visibility = driverMissing ? Visibility.Visible : Visibility.Collapsed;
        EyeState.Visibility = driverMissing ? Visibility.Collapsed : Visibility.Visible;
        Dot(EyeDot, s.NativeEyeActive ? "DotSuccessStyle" : "DotStyle");
        EyeRate.Text = s.NativeEyeActive ? Labels.Hz(s.NativeEyeHz) : "—";

        CoreProfile.Text = s.ActiveProfileName;
        Dot(CoreDot, s.TrackingEnabled ? "DotSuccessStyle" : "DotCautionStyle");
        CoreState.Text = s.TrackingEnabled ? "运行中" : "已暂停";

        VrcState.Visibility = s.VrchatConnected ? Visibility.Visible : Visibility.Collapsed;
        VrcSearching.Visibility = s.VrchatConnected ? Visibility.Collapsed : Visibility.Visible;
        VrcSearching.IsActive = !s.VrchatConnected;
        var sending = s.TrackingEnabled && s.OscTxHz > 0.5f;
        Dot(VrcDot, sending ? "DotSuccessStyle" : "DotStyle");
        VrcRate.Text = sending ? Labels.Hz(s.OscTxHz) : "0 Hz";
        AvatarLine.Text = HasAvatar(s)
            ? $"{_session.AvatarName(s.CurrentAvatarId)} · {s.MatchedFloatParams + s.MatchedBinaryParams} 参数"
            : "—";
        UpdateCoverage();
    }

    static bool HasAvatar(DaemonStatus s) => s.VrchatConnected && s.CurrentAvatarId.Length > 0;

    void UpdateCoverage()
    {
        var s = _session.Status;
        var known = HasAvatar(s);
        var driven = s.DrivenChannelIds.ToHashSet();
        CoverageIcon.Visibility = known ? Visibility.Visible : Visibility.Collapsed;
        if (known)
        {
            ToolTipService.SetToolTip(CoverageIcon, _session.AvatarName(s.CurrentAvatarId));
        }
        foreach (var row in _regions)
        {
            var count = row.Ids.Count(driven.Contains);
            row.Driven = !known || count > 0;
            row.Coverage.Visibility = known ? Visibility.Visible : Visibility.Collapsed;
            row.Coverage.Text = $"{count}/{row.Ids.Length}";
            row.Coverage.Style = S(count == row.Ids.Length ? "CoverageTextStyle" : "CoveragePartialTextStyle");
        }
        _firstFrame = true;
    }

    void OnRendering(object? sender, object e)
    {
        var frame = _session.Frame;
        if (!_firstFrame && ReferenceEquals(frame, _lastFrame))
        {
            return;
        }
        _firstFrame = false;
        _lastFrame = frame;

        foreach (var row in _regions)
        {
            if (frame == null || frame.TunedUe.Count == 0)
            {
                row.Meter.Clear();
                continue;
            }
            var level = row.Ids.Max(id => Math.Abs(Ue.At(frame.TunedUe, id)));
            if (row.Driven)
            {
                row.Meter.Set(0, level);
            }
            else
            {
                row.Meter.Set(level, 0);
            }
        }

        var eye = frame?.Eye;
        var eyeOn = eye != null && (eye.NativeValid || _session.Status.ActiveGazeSource != ActiveGazeSourceKind.ActiveGazeNone);
        EyeL.SetActive(eyeOn);
        EyeR.SetActive(eyeOn);
        if (eyeOn)
        {
            EyeL.Update(eye!.LeftGazeX, eye.LeftGazeY, eye.LeftPupilMm, eye.LeftOpenness, eye.BlinkFrozen);
            EyeR.Update(eye.RightGazeX, eye.RightGazeY, eye.RightPupilMm, eye.RightOpenness, eye.BlinkFrozen);
            PupilL.Text = Mm(eye.LeftPupilMm);
            PupilR.Text = Mm(eye.RightPupilMm);
            OpenL.Text = Percent(eye.LeftOpenness);
            OpenR.Text = Percent(eye.RightOpenness);
            IpdLive.Text = Mm(eye.IpdLiveMm, "0.0");
        }
        else
        {
            PupilL.Text = PupilR.Text = OpenL.Text = OpenR.Text = IpdLive.Text = "—";
        }
    }

    static string Mm(float v, string format = "0.00") =>
        float.IsFinite(v) && v > 0 ? v.ToString(format, CultureInfo.InvariantCulture) + " mm" : "—";

    static string Percent(float v) =>
        float.IsFinite(v) ? $"{Math.Clamp(v, 0, 1) * 100:0}%" : "—";

    async void OnInstallDriver(object sender, RoutedEventArgs e)
    {
        InstallDriverButton.IsEnabled = false;
        InstallRing.Visibility = Visibility.Visible;
        InstallRing.IsActive = true;
        await _session.TryCallAsync(new Request { DriverAction = new() { Action = DriverActionKind.DriverInstall } });
        await _session.RefreshStatusAsync();
        InstallRing.IsActive = false;
        InstallRing.Visibility = Visibility.Collapsed;
        InstallDriverButton.IsEnabled = true;
    }

    void OnOpenFace(object sender, RoutedEventArgs e) => App.Window?.NavigateTo("face");

    void OnOpenEyes(object sender, RoutedEventArgs e) => App.Window?.NavigateTo("eyes");
}
