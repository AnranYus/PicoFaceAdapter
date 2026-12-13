using System.Diagnostics;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using PicoFaceAdapter.Ipc.Proto;
using PicoFaceAdapter.UI.Core;

namespace PicoFaceAdapter.UI.Pages;

public sealed partial class SettingsPage : Page
{
    static readonly string[] Themes = ["system", "light", "dark"];

    readonly CoreSession _session = CoreSession.Current;
    readonly SettingsEditor _settings;
    bool _syncing;
    bool _driverBusy;

    public SettingsPage()
    {
        InitializeComponent();
        _settings = new SettingsEditor(_session, DispatcherQueue);
        AutostartSwitch.Toggled += (_, _) => Edit(s => s.AutoStartOnLogin = AutostartSwitch.IsOn);
        ThemeBox.SelectionChanged += (_, _) =>
        {
            if (ThemeBox.SelectedIndex >= 0)
            {
                Edit(s => s.UiTheme = Themes[ThemeBox.SelectedIndex]);
            }
        };
        var version = typeof(App).Assembly.GetName().Version;
        AppVersionText.Text = version == null ? string.Empty : $"{version.Major}.{version.Minor}.{version.Build}";
        Loaded += OnLoaded;
        Unloaded += OnUnloaded;
    }

    void OnLoaded(object sender, RoutedEventArgs e)
    {
        _session.SettingsChanged += RenderSettings;
        _session.StatusChanged += RenderStatus;
        RenderSettings();
        RenderStatus();
    }

    void OnUnloaded(object sender, RoutedEventArgs e)
    {
        _session.SettingsChanged -= RenderSettings;
        _session.StatusChanged -= RenderStatus;
        _settings.Flush();
    }

    void Edit(Action<AppSettingsData> change)
    {
        if (!_syncing)
        {
            _settings.Edit(change);
        }
    }

    void RenderSettings()
    {
        _syncing = true;
        var s = _session.Settings;
        AutostartSwitch.IsOn = s.AutoStartOnLogin;
        ThemeBox.SelectedIndex = Math.Max(0, Array.IndexOf(Themes, s.UiTheme));
        _syncing = false;
    }

    static Style S(string key) => (Style)Application.Current.Resources[key];

    static Border Check(string label, bool ok)
    {
        var content = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6 };
        content.Children.Add(new FontIcon { Glyph = ok ? "" : "", FontSize = 11 });
        content.Children.Add(new TextBlock { Text = label, FontSize = 12 });
        var chip = new Border { Style = S(ok ? "SuccessChipStyle" : "ChipStyle"), Child = content, VerticalAlignment = VerticalAlignment.Center };
        Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(chip, $"{label} {(ok ? "✓" : "✗")}");
        return chip;
    }

    void RenderStatus()
    {
        var st = _session.Status;
        CoreText.Text = string.IsNullOrEmpty(st.Version) ? "—" : $"{st.Version} · {Labels.Uptime(st.UptimeSecs)}";

        var d = st.DriverStatus ?? new DriverStatusInfo();
        DriverChips.Children.Clear();
        DriverChips.Children.Add(Check("已注册", d.InstalledInOpenvr));
        DriverChips.Children.Add(Check("驱动文件", d.DllPresent));
        DriverChips.Children.Add(Check("备份", d.BackupExists));

        var installed = d.InstalledInOpenvr && d.DllPresent;
        UninstallButton.Visibility = d.InstalledInOpenvr || d.DllPresent ? Visibility.Visible : Visibility.Collapsed;
        InstallText.Text = installed ? "重新安装" : "安装";
        InstallButton.Style = installed ? S("DefaultButtonStyle") : S("AccentButtonStyle");
        InstallButton.IsEnabled = !_driverBusy;
        UninstallButton.IsEnabled = !_driverBusy;

        DriverDirText.Text = string.IsNullOrEmpty(d.DriverDir) ? "—" : d.DriverDir;
        ToolTipService.SetToolTip(DriverDirText, string.IsNullOrEmpty(d.DriverDir) ? null : d.DriverDir);
        DriverDirButton.IsEnabled = Directory.Exists(d.DriverDir);
        OpenVrPathsText.Text = string.IsNullOrEmpty(d.OpenvrpathsFile) ? "—" : d.OpenvrpathsFile;
        ToolTipService.SetToolTip(OpenVrPathsText, string.IsNullOrEmpty(d.OpenvrpathsFile) ? null : d.OpenvrpathsFile);
        OpenVrPathsButton.IsEnabled = !string.IsNullOrEmpty(d.OpenvrpathsFile);
    }

    void OnInstall(object sender, RoutedEventArgs e) => RunDriver(DriverActionKind.DriverInstall, InstallText, InstallRing);

    void OnUninstall(object sender, RoutedEventArgs e) => RunDriver(DriverActionKind.DriverUninstall, UninstallText, UninstallRing);

    async void RunDriver(DriverActionKind action, TextBlock text, ProgressRing ring)
    {
        if (_driverBusy)
        {
            return;
        }
        _driverBusy = true;
        text.Opacity = 0;
        ring.IsActive = true;
        ring.Visibility = Visibility.Visible;
        RenderStatus();
        try
        {
            await _session.TryCallAsync(new Request { DriverAction = new DriverActionReq { Action = action } });
            await _session.RefreshStatusAsync();
        }
        finally
        {
            _driverBusy = false;
            text.Opacity = 1;
            ring.IsActive = false;
            ring.Visibility = Visibility.Collapsed;
            RenderStatus();
        }
    }

    static void Reveal(string path, bool select)
    {
        try
        {
            var args = select ? $"/select,\"{path}\"" : $"\"{path}\"";
            Process.Start(new ProcessStartInfo("explorer.exe", args) { UseShellExecute = true })?.Dispose();
        }
        catch (Exception)
        {
        }
    }

    void OnOpenDriverDir(object sender, RoutedEventArgs e) => Reveal(_session.Status.DriverStatus?.DriverDir ?? string.Empty, false);

    void OnOpenVrPaths(object sender, RoutedEventArgs e) => Reveal(_session.Status.DriverStatus?.OpenvrpathsFile ?? string.Empty, true);

    async void OnShutdown(object sender, RoutedEventArgs e)
    {
        ShutdownButton.IsEnabled = false;
        try
        {
            await _session.CallAsync(new Request { ShutdownDaemon = new ShutdownDaemonReq { Force = false } });
        }
        catch (CoreException ex) when (ex.Code == "STEAMVR_ACTIVE")
        {
            var dialog = new ContentDialog
            {
                XamlRoot = XamlRoot,
                RequestedTheme = App.Window?.Theme ?? ElementTheme.Default,
                Title = "SteamVR 正在使用",
                PrimaryButtonText = "仍然退出",
                CloseButtonText = "取消",
                DefaultButton = ContentDialogButton.Close,
            };
            if (await dialog.ShowAsync() == ContentDialogResult.Primary)
            {
                await _session.TryCallAsync(new Request { ShutdownDaemon = new ShutdownDaemonReq { Force = true } });
            }
        }
        catch (CoreException ex) when (ex.Code != "DISCONNECTED")
        {
            _session.Raise(new Notice(InfoBarSeverity.Error, Labels.Error(ex.Code), ex.Message));
        }
        finally
        {
            ShutdownButton.IsEnabled = true;
        }
    }
}
