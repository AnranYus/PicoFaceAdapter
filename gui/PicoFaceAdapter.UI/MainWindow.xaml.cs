using System.Runtime.InteropServices;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media.Animation;
using PicoFaceAdapter.Ipc.Proto;
using PicoFaceAdapter.UI.Core;
using PicoFaceAdapter.UI.Pages;
using Windows.Graphics;

namespace PicoFaceAdapter.UI;

public sealed partial class MainWindow : Window
{
    static readonly Dictionary<string, Type> PageTypes = new()
    {
        ["overview"] = typeof(OverviewPage),
        ["face"] = typeof(FacePage),
        ["eyes"] = typeof(EyesPage),
        ["profiles"] = typeof(ProfilesPage),
        ["output"] = typeof(OutputPage),
        ["settings"] = typeof(SettingsPage),
    };

    readonly CoreSession _session = CoreSession.Current;
    readonly DispatcherQueueTimer _noticeTimer;

    public MainWindow()
    {
        InitializeComponent();
        ExtendsContentIntoTitleBar = true;
        SetTitleBar(AppTitleBar);
        AppWindow.TitleBar.PreferredHeightOption = TitleBarHeightOption.Tall;

        var icon = Path.Combine(AppContext.BaseDirectory, "Assets", "app.ico");
        if (File.Exists(icon))
        {
            AppWindow.SetIcon(icon);
        }

        var scale = GetDpiForWindow(WinRT.Interop.WindowNative.GetWindowHandle(this)) / 96.0;
        AppWindow.Resize(new SizeInt32((int)(1280 * scale), (int)(860 * scale)));
        if (AppWindow.Presenter is OverlappedPresenter presenter)
        {
            presenter.PreferredMinimumWidth = (int)(900 * scale);
            presenter.PreferredMinimumHeight = (int)(600 * scale);
        }

        _noticeTimer = DispatcherQueue.CreateTimer();
        _noticeTimer.Interval = TimeSpan.FromSeconds(6);
        _noticeTimer.IsRepeating = false;
        _noticeTimer.Tick += (_, _) => NoticeBar.IsOpen = false;

        _session.LinkChanged += UpdateLink;
        _session.StatusChanged += UpdateStatus;
        _session.ProfilesChanged += UpdateProfiles;
        _session.SettingsChanged += ApplyTheme;
        _session.NoticeRaised += ShowNotice;

        AppWindow.Changed += (_, _) => UpdateVisibility();
        Closed += (_, _) => _session.Stop();

        Nav.SelectedItem = Nav.MenuItems[0];
        UpdateLink();
        UpdateStatus();
        _session.Start(DispatcherQueue);
    }

    public void NavigateTo(string tag)
    {
        var item = Nav.MenuItems.Concat(Nav.FooterMenuItems)
            .OfType<NavigationViewItem>()
            .FirstOrDefault(i => (string)i.Tag == tag);
        if (item != null)
        {
            Nav.SelectedItem = item;
        }
    }

    public ElementTheme Theme => Root.ActualTheme;

    void OnNavSelectionChanged(NavigationView sender, NavigationViewSelectionChangedEventArgs args)
    {
        if (args.SelectedItem is NavigationViewItem item && PageTypes.TryGetValue((string)item.Tag, out var type)
            && ContentFrame.CurrentSourcePageType != type)
        {
            ContentFrame.Navigate(type, null, new EntranceNavigationTransitionInfo());
        }
    }

    void OnPaneToggleRequested(TitleBar sender, object args)
    {
        Nav.IsPaneOpen = !Nav.IsPaneOpen;
    }

    void UpdateLink()
    {
        var online = _session.IsOnline;
        var connecting = _session.Link == CoreLink.Connecting;
        OfflinePanel.Visibility = online ? Visibility.Collapsed : Visibility.Visible;
        ContentFrame.Visibility = online ? Visibility.Visible : Visibility.Collapsed;
        foreach (var item in Nav.MenuItems.Concat(Nav.FooterMenuItems).OfType<NavigationViewItem>())
        {
            item.IsEnabled = online;
        }
        ProfileButton.Visibility = online ? Visibility.Visible : Visibility.Collapsed;
        PauseButton.Visibility = online ? Visibility.Visible : Visibility.Collapsed;
        OfflineTitle.Text = connecting ? "正在连接核心" : "未连接核心";
        LaunchRing.IsActive = connecting;
        LaunchRing.Visibility = connecting ? Visibility.Visible : Visibility.Collapsed;
        LaunchButton.IsEnabled = !connecting;
        if (!online)
        {
            NoticeBar.IsOpen = false;
        }
    }

    void UpdateStatus()
    {
        var paused = _session.IsOnline && !_session.Status.TrackingEnabled;
        PauseButton.IsChecked = paused;
        PauseIcon.Glyph = paused ? "" : "";
        var label = paused ? "恢复追踪" : "暂停追踪";
        ToolTipService.SetToolTip(PauseButton, label);
        Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(PauseButton, label);
        SyncProfileSelection();
    }

    void UpdateProfiles()
    {
        ProfileMenu.Items.Clear();
        foreach (var profile in _session.Profiles)
        {
            var id = profile.Id;
            var item = new RadioMenuFlyoutItem { Text = profile.Name, GroupName = "active-profile", Tag = id };
            item.Click += async (_, _) => await Activate(id);
            ProfileMenu.Items.Add(item);
        }
        SyncProfileSelection();
    }

    void SyncProfileSelection()
    {
        var activeId = _session.Status.ActiveProfileId;
        var name = _session.Profiles.FirstOrDefault(p => p.Id == activeId)?.Name ?? _session.Status.ActiveProfileName;
        ProfileName.Text = name;
        ToolTipService.SetToolTip(ProfileButton, name);
        foreach (var item in ProfileMenu.Items.OfType<RadioMenuFlyoutItem>())
        {
            item.IsChecked = (string)item.Tag == activeId;
        }
    }

    async Task Activate(string id)
    {
        if (id != _session.Status.ActiveProfileId)
        {
            await _session.TryCallAsync(new Request { SetActiveProfile = new() { Id = id } });
            await _session.RefreshStatusAsync();
        }
        SyncProfileSelection();
    }

    async void OnPauseClicked(object sender, RoutedEventArgs e)
    {
        var enable = !_session.Status.TrackingEnabled;
        await _session.TryCallAsync(new Request { SetTrackingEnabled = new() { Enabled = enable } });
        await _session.RefreshStatusAsync();
        UpdateStatus();
    }

    void OnLaunchClicked(object sender, RoutedEventArgs e)
    {
        if (!_session.LaunchCore())
        {
            NoticeBar.Severity = InfoBarSeverity.Error;
            NoticeBar.Title = "找不到核心程序";
            NoticeBar.Message = CoreSession.DaemonPath;
            NoticeBar.IsOpen = true;
            _noticeTimer.Stop();
            _noticeTimer.Start();
        }
        UpdateLink();
    }

    void ShowNotice(Notice notice)
    {
        NoticeBar.Severity = notice.Severity;
        NoticeBar.Title = notice.Title;
        NoticeBar.Message = notice.Message;
        NoticeBar.IsOpen = true;
        _noticeTimer.Stop();
        _noticeTimer.Start();
    }

    void ApplyTheme()
    {
        var theme = _session.Settings.UiTheme switch
        {
            "light" => ElementTheme.Light,
            "dark" => ElementTheme.Dark,
            _ => ElementTheme.Default,
        };
        Root.RequestedTheme = theme;
        AppWindow.TitleBar.PreferredTheme = theme switch
        {
            ElementTheme.Light => TitleBarTheme.Light,
            ElementTheme.Dark => TitleBarTheme.Dark,
            _ => TitleBarTheme.UseDefaultAppMode,
        };
    }

    void UpdateVisibility()
    {
        var minimized = AppWindow.Presenter is OverlappedPresenter p && p.State == OverlappedPresenterState.Minimized;
        _session.SetWindowVisible(AppWindow.IsVisible && !minimized);
    }

    [LibraryImport("user32.dll")]
    private static partial uint GetDpiForWindow(IntPtr hwnd);
}
