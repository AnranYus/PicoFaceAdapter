using System.Globalization;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using PicoFaceAdapter.Ipc.Proto;
using PicoFaceAdapter.UI.Controls;
using PicoFaceAdapter.UI.Core;

namespace PicoFaceAdapter.UI.Pages;

public sealed partial class EyesPage : Page
{
    const uint CalibrationSampleMs = 500;
    const long CalibrationGraceMs = 2500;

    readonly CoreSession _session = CoreSession.Current;
    readonly EditCommitter _committer;
    EyeTuningData _eye = new();
    IDisposable? _telemetry;
    TelemetryFrame? _lastFrame;
    bool _frameDirty = true;
    bool _syncing;
    bool _calibrating;
    long _calibrationStart;
    (float Yaw, float Pitch) _calibrationBaseline;

    public EyesPage()
    {
        InitializeComponent();
        _committer = new EditCommitter(_session, DispatcherQueue, TimeSpan.FromMilliseconds(400), true, r =>
        {
            if (r.ProfileData != null)
            {
                _session.ApplyProfileData(r.ProfileData);
            }
        });
        _committer.Settled += SyncFromProfile;

        SourceSeg.SelectionChanged += (_, i) => Edit(e => e.SourceMode = (GazeSourceMode)i);
        HFovSlider.ValueChanged += (_, v) => Edit(e => e.HorizontalFovDeg = (float)v);
        VFovSlider.ValueChanged += (_, v) => Edit(e => e.VerticalFovDeg = (float)v);
        YawGainSlider.ValueChanged += (_, v) => Edit(e => e.YawGain = (float)v);
        PitchGainSlider.ValueChanged += (_, v) => Edit(e => e.PitchGain = (float)v);
        InvertXToggle.Click += (_, _) => Edit(e => e.InvertX = InvertXToggle.IsChecked == true);
        InvertYToggle.Click += (_, _) => Edit(e => e.InvertY = InvertYToggle.IsChecked == true);
        ConvergenceSlider.ValueChanged += (_, v) => Edit(e => e.ConvergenceGain = (float)v);
        SyncSeg.SelectionChanged += (_, i) => Edit(e => e.SyncMode = (GazeSyncMode)i);
        SoftBlendSlider.ValueChanged += (_, v) => Edit(e => e.SoftSyncBlend = (float)v);
        LidSeg.SelectionChanged += (_, i) => Edit(e => e.EyelidMode = (EyelidSourceMode)i);
        LidWeightSlider.ValueChanged += (_, v) => Edit(e => e.EyelidNativeWeight = (float)v);
        PupilSeg.SelectionChanged += (_, i) => Edit(e => e.PupilMode = (PupilMappingMode)i);
        MinSpanSlider.ValueChanged += (_, v) => Edit(e => e.PupilAutoMinSpanMm = (float)v);
        ManualMinSlider.ValueChanged += (_, v) => Edit(e =>
        {
            e.PupilManualMinMm = (float)v;
            e.PupilManualMaxMm = Math.Max(e.PupilManualMaxMm, e.PupilManualMinMm + 0.1f);
        });
        ManualMaxSlider.ValueChanged += (_, v) => Edit(e => e.PupilManualMaxMm = Math.Max((float)v, e.PupilManualMinMm + 0.1f));
        FixedSlider.ValueChanged += (_, v) => Edit(e => e.PupilFixedValue = (float)v);
        BiasSlider.ValueChanged += (_, v) => Edit(e => e.PupilBias = (float)v);
        ScaleSlider.ValueChanged += (_, v) => Edit(e => e.PupilScale = (float)v);
        AverageSwitch.Toggled += (_, _) => Edit(e => e.PupilAverageLr = AverageSwitch.IsOn);
        DropoutSlider.ValueChanged += (_, v) => Edit(e => e.PupilDropoutHoldSecs = (float)v);
        BlinkSwitch.Toggled += (_, _) => Edit(e => e.BlinkFreezeEnabled = BlinkSwitch.IsOn);
        EnterSlider.ValueChanged += (_, v) => Edit(e =>
        {
            e.BlinkFreezeEnter = (float)v;
            e.BlinkFreezeExit = Math.Min(e.BlinkFreezeExit, e.BlinkFreezeEnter);
        });
        ExitSlider.ValueChanged += (_, v) => Edit(e => e.BlinkFreezeExit = Math.Min((float)v, e.BlinkFreezeEnter));
        UnfreezeSlider.ValueChanged += (_, v) => Edit(e => e.BlinkUnfreezeMs = (float)v);

        Loaded += OnLoaded;
        Unloaded += OnUnloaded;
        SizeChanged += (_, e) => Reflow(e.NewSize.Width);
    }

    void OnLoaded(object sender, RoutedEventArgs e)
    {
        _session.ProfileChanged += OnProfileChanged;
        _session.StatusChanged += UpdateStatus;
        _telemetry = _session.DemandTelemetry();
        CompositionTarget.Rendering += OnRendering;
        SyncFromProfile();
        UpdateStatus();
    }

    void OnUnloaded(object sender, RoutedEventArgs e)
    {
        _session.ProfileChanged -= OnProfileChanged;
        _session.StatusChanged -= UpdateStatus;
        CompositionTarget.Rendering -= OnRendering;
        _telemetry?.Dispose();
        _telemetry = null;
        _committer.Flush();
    }

    void Reflow(double width)
    {
        var narrow = width < 1000;
        Grid.SetColumn(RightColumn, narrow ? 0 : 1);
        Grid.SetRow(RightColumn, narrow ? 1 : 0);
        Columns.ColumnDefinitions[1].Width = narrow ? new GridLength(0) : new GridLength(1, GridUnitType.Star);
        Columns.ColumnSpacing = narrow ? 0 : 16;
    }

    void OnProfileChanged()
    {
        SyncFromProfile();
        UpdateStatus();
    }

    void SyncFromProfile()
    {
        if (_committer.IsBusy || _session.ActiveProfile == null)
        {
            return;
        }
        _eye = _session.ActiveProfile.EyeTuning?.Clone() ?? new EyeTuningData();
        Render();
    }

    void Edit(Action<EyeTuningData> change)
    {
        if (_syncing || _session.ActiveProfile == null)
        {
            return;
        }
        var eye = _eye.Clone();
        change(eye);
        _eye = eye;
        var snapshot = eye.Clone();
        _committer.Push(persist =>
        {
            var payload = snapshot.Clone();
            if (_session.ActiveProfile?.EyeTuning is { } current)
            {
                payload.ZeroYawOffsetRad = current.ZeroYawOffsetRad;
                payload.ZeroPitchOffsetRad = current.ZeroPitchOffsetRad;
            }
            return new Request { PatchEyeTuning = new PatchEyeTuningReq { EyeTuning = payload, PersistToDisk = persist } };
        });
        Render();
    }

    static Visibility Show(bool visible) => visible ? Visibility.Visible : Visibility.Collapsed;

    void Render()
    {
        _syncing = true;
        var e = _eye;
        SourceSeg.SelectedIndex = (int)e.SourceMode;
        HFovSlider.Value = e.HorizontalFovDeg;
        VFovSlider.Value = e.VerticalFovDeg;
        YawGainSlider.Value = e.YawGain;
        PitchGainSlider.Value = e.PitchGain;
        InvertXToggle.IsChecked = e.InvertX;
        InvertYToggle.IsChecked = e.InvertY;
        ConvergenceSlider.Value = e.ConvergenceGain;
        SyncSeg.SelectedIndex = (int)e.SyncMode;
        SoftBlendSlider.Value = e.SoftSyncBlend;
        SoftBlendSlider.Visibility = Show(e.SyncMode == GazeSyncMode.GazeSyncSoft);

        LidSeg.SelectedIndex = (int)e.EyelidMode;
        LidWeightSlider.Value = e.EyelidNativeWeight;
        LidWeightSlider.Visibility = Show(e.EyelidMode == EyelidSourceMode.EyelidBlended);

        var mode = e.PupilMode;
        PupilSeg.SelectedIndex = (int)mode;
        var auto = mode is PupilMappingMode.PupilAutoCalibrate or PupilMappingMode.PupilBiasScale;
        MinSpanSlider.Value = e.PupilAutoMinSpanMm;
        MinSpanSlider.Visibility = Show(auto);
        ResetRangeRow.Visibility = Show(auto);
        var manual = mode == PupilMappingMode.PupilManualRange;
        ManualMinSlider.Value = e.PupilManualMinMm;
        ManualMaxSlider.Minimum = Math.Min(7.9, Math.Max(1.1, e.PupilManualMinMm + 0.1));
        ManualMaxSlider.Value = e.PupilManualMaxMm;
        ManualMinSlider.Visibility = Show(manual);
        ManualMaxSlider.Visibility = Show(manual);
        CaptureRow.Visibility = Show(manual);
        FixedSlider.Value = e.PupilFixedValue;
        FixedSlider.Visibility = Show(mode == PupilMappingMode.PupilFixedOverride);
        BiasSlider.Value = e.PupilBias;
        ScaleSlider.Value = e.PupilScale;
        BiasSlider.Visibility = Show(mode == PupilMappingMode.PupilBiasScale);
        ScaleSlider.Visibility = Show(mode == PupilMappingMode.PupilBiasScale);
        AverageSwitch.IsOn = e.PupilAverageLr;
        DropoutSlider.Value = e.PupilDropoutHoldSecs;

        BlinkSwitch.IsOn = e.BlinkFreezeEnabled;
        EnterSlider.Value = e.BlinkFreezeEnter;
        ExitSlider.Maximum = Math.Max(0.06, e.BlinkFreezeEnter);
        ExitSlider.Value = e.BlinkFreezeExit;
        UnfreezeSlider.Value = e.BlinkUnfreezeMs;
        var blink = Show(e.BlinkFreezeEnabled);
        BlinkMeter.Visibility = blink;
        EnterSlider.Visibility = blink;
        ExitSlider.Visibility = blink;
        UnfreezeSlider.Visibility = blink;
        BlinkMeter.SetThresholds(e.BlinkFreezeExit, e.BlinkFreezeEnter, e.BlinkFreezeEnabled);
        _syncing = false;
        _frameDirty = true;
    }

    void UpdateStatus()
    {
        var s = _session.Status;
        var (dot, text) = s.ActiveGazeSource switch
        {
            ActiveGazeSourceKind.ActiveGazeNative3D => ("DotSuccessStyle", "原生 3D"),
            ActiveGazeSourceKind.ActiveGazeUdp29765 => ("DotSuccessStyle", "面捕"),
            _ => ("DotStyle", "—"),
        };
        ActiveSourceDot.Style = (Style)Application.Current.Resources[dot];
        ActiveSourceText.Text = text;
        UpdateCalibrationUi();
    }

    bool HasZero()
    {
        var eye = _session.ActiveProfile?.EyeTuning;
        return eye != null && (Math.Abs(eye.ZeroYawOffsetRad) > 1e-6 || Math.Abs(eye.ZeroPitchOffsetRad) > 1e-6);
    }

    void UpdateCalibrationUi()
    {
        CalibrateButton.IsEnabled = _session.Status.NativeEyeActive && !_calibrating;
        ResetZeroButton.IsEnabled = HasZero() && !_calibrating;
        CalibrateIcon.Visibility = Show(!_calibrating);
        CalibrateRing.Visibility = Show(_calibrating);
        EyeL.SetCalibrating(_calibrating);
        EyeR.SetCalibrating(_calibrating);
    }

    async void OnCalibrate(object sender, RoutedEventArgs e)
    {
        if (_calibrating)
        {
            return;
        }
        var eye = _session.ActiveProfile?.EyeTuning;
        _calibrationBaseline = (eye?.ZeroYawOffsetRad ?? 0, eye?.ZeroPitchOffsetRad ?? 0);
        _calibrating = true;
        _calibrationStart = 0;
        CalibrateRing.Value = 0;
        UpdateCalibrationUi();
        var resp = await _session.TryCallAsync(new Request { CalibrateGazeZero = new CalibrateGazeZeroReq { SampleMs = CalibrationSampleMs } });
        if (resp == null)
        {
            _calibrating = false;
            UpdateCalibrationUi();
            return;
        }
        _calibrationStart = Environment.TickCount64;
    }

    void TickCalibration()
    {
        if (!_calibrating || _calibrationStart == 0)
        {
            return;
        }
        var elapsed = Environment.TickCount64 - _calibrationStart;
        CalibrateRing.Value = Math.Min(100, elapsed * 100.0 / CalibrationSampleMs);
        if (elapsed < CalibrationSampleMs)
        {
            return;
        }
        var eye = _session.ActiveProfile?.EyeTuning;
        var changed = eye != null
            && (eye.ZeroYawOffsetRad != _calibrationBaseline.Yaw || eye.ZeroPitchOffsetRad != _calibrationBaseline.Pitch);
        if (!changed && elapsed < CalibrationSampleMs + CalibrationGraceMs)
        {
            return;
        }
        _calibrating = false;
        UpdateCalibrationUi();
        if (changed)
        {
            EyeL.PlayRipple();
            EyeR.PlayRipple();
        }
    }

    async void OnResetZero(object sender, RoutedEventArgs e)
    {
        var resp = await _session.TryCallAsync(new Request { ResetGazeZero = new ResetGazeZeroReq() });
        if (resp?.ProfileData != null)
        {
            _session.ApplyProfileData(resp.ProfileData);
        }
        UpdateCalibrationUi();
    }

    async void OnResetPupilRange(object sender, RoutedEventArgs e)
    {
        await _session.TryCallAsync(new Request { PupilCalibration = new PupilCalibrationReq { Op = PupilCalibrationOp.PupilCalResetAuto } });
    }

    void OnCaptureMin(object sender, RoutedEventArgs e) => Capture(PupilCalibrationOp.PupilCalSetMinNow);

    void OnCaptureMax(object sender, RoutedEventArgs e) => Capture(PupilCalibrationOp.PupilCalSetMaxNow);

    async void Capture(PupilCalibrationOp op)
    {
        _committer.Flush();
        var resp = await _session.TryCallAsync(new Request { PupilCalibration = new PupilCalibrationReq { Op = op } });
        if (resp?.ProfileData != null)
        {
            _session.ApplyProfileData(resp.ProfileData);
        }
    }

    static string Mm(float v, string format = "0.00") =>
        float.IsFinite(v) && v > 0 ? v.ToString(format, CultureInfo.InvariantCulture) : "—";

    void OnRendering(object? sender, object e)
    {
        TickCalibration();
        var frame = _session.Frame;
        if (!_frameDirty && ReferenceEquals(frame, _lastFrame))
        {
            return;
        }
        _frameDirty = false;
        _lastFrame = frame;

        var eye = frame?.Eye;
        var on = eye != null && (eye.NativeValid || _session.Status.ActiveGazeSource != ActiveGazeSourceKind.ActiveGazeNone);
        EyeL.SetActive(on);
        EyeR.SetActive(on);
        if (!on)
        {
            MmL.Text = MmR.Text = OpenL.Text = OpenR.Text = IpdText.Text = "—";
            IpdHwText.Text = "IPD";
            FreezeActive.Opacity = 0;
            PupilLText.Text = "L —";
            PupilRText.Text = "R —";
            NormText.Text = "→ —";
            RenderPupilBand(null);
            BlinkMeter.SetClosure(0);
            return;
        }

        EyeL.Update(eye!.LeftGazeX, eye.LeftGazeY, eye.LeftPupilMm, eye.LeftOpenness, eye.BlinkFrozen);
        EyeR.Update(eye.RightGazeX, eye.RightGazeY, eye.RightPupilMm, eye.RightOpenness, eye.BlinkFrozen);
        MmL.Text = Mm(eye.LeftPupilMm) + " mm";
        MmR.Text = Mm(eye.RightPupilMm) + " mm";
        OpenL.Text = $"{Math.Clamp(eye.LeftOpenness, 0, 1) * 100:0}%";
        OpenR.Text = $"{Math.Clamp(eye.RightOpenness, 0, 1) * 100:0}%";
        IpdText.Text = Mm(eye.IpdLiveMm, "0.0") + " mm";
        IpdHwText.Text = "IPD · " + Mm(eye.IpdHardwareMm, "0.0") + " mm";
        if (FreezeActive.Opacity > 0 != eye.BlinkFrozen)
        {
            FreezeActive.Opacity = eye.BlinkFrozen ? 1 : 0;
            Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(FreezeActive, eye.BlinkFrozen ? "注视已冻结" : "注视跟随");
        }

        PupilLText.Text = "L " + Mm(eye.LeftPupilMm);
        PupilRText.Text = "R " + Mm(eye.RightPupilMm);
        NormText.Text = "→ " + (float.IsFinite(eye.TunedPupilNorm) ? eye.TunedPupilNorm.ToString("0.00", CultureInfo.InvariantCulture) : "—");
        RenderPupilBand(eye);

        BlinkMeter.SetClosure(1 - 0.5 * (Math.Clamp(eye.LeftOpenness, 0, 1) + Math.Clamp(eye.RightOpenness, 0, 1)));
    }

    void RenderPupilBand(EyeTelemetry? eye)
    {
        double? lo = null;
        double? hi = null;
        switch (_eye.PupilMode)
        {
            case PupilMappingMode.PupilManualRange:
                lo = _eye.PupilManualMinMm;
                hi = _eye.PupilManualMaxMm;
                break;
            case PupilMappingMode.PupilAutoCalibrate:
            case PupilMappingMode.PupilBiasScale:
                if (eye != null && eye.PupilAutoMaxMm > eye.PupilAutoMinMm)
                {
                    lo = eye.PupilAutoMinMm;
                    hi = eye.PupilAutoMaxMm;
                }
                break;
        }
        PupilBar.Set(lo, hi, eye?.LeftPupilMm, eye?.RightPupilMm);
        RangeText.Text = lo is double a && hi is double b
            ? $"{a.ToString("0.00", CultureInfo.InvariantCulture)} – {b.ToString("0.00", CultureInfo.InvariantCulture)}"
            : string.Empty;
    }
}
