using System.Diagnostics;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml.Controls;
using PicoFaceAdapter.Ipc.Proto;

namespace PicoFaceAdapter.UI.Core;

public enum CoreLink
{
    Connecting,
    Online,
    Offline,
}

public sealed record Notice(InfoBarSeverity Severity, string Title, string Message);

public sealed class CoreSession
{
    public const string DaemonExeName = "pico-daemon.exe";
    const uint TelemetryHz = 60;
    static readonly TimeSpan LaunchGrace = TimeSpan.FromSeconds(8);
    static readonly long FrameStaleMs = 500;

    public static CoreSession Current { get; } = new();

    DispatcherQueue? _ui;
    DispatcherQueueTimer? _pollTimer;
    CoreClient? _client;
    readonly CancellationTokenSource _life = new();
    DateTime _launchDeadline = DateTime.MinValue;
    bool _autoLaunchTried;
    bool _polling;
    bool _reloadingProfile;
    bool _reloadAgain;
    int _telemetryDemand;
    bool _windowVisible = true;
    bool _telemetryOn;
    TelemetryFrame? _frame;
    long _frameAt;
    Dictionary<string, ChannelDescriptor> _channelsByName = new();

    public CoreLink Link { get; private set; } = CoreLink.Connecting;
    public bool IsOnline => Link == CoreLink.Online;
    public DaemonStatus Status { get; private set; } = new();
    public IReadOnlyList<ChannelDescriptor> Channels { get; private set; } = [];
    public ProfileData? ActiveProfile { get; private set; }
    public IReadOnlyList<ProfileSummary> Profiles { get; private set; } = [];
    public AppSettingsData Settings { get; private set; } = new();
    public AvatarBindingList Avatars { get; private set; } = new();

    public event Action? LinkChanged;
    public event Action? StatusChanged;
    public event Action? CatalogChanged;
    public event Action? ProfileChanged;
    public event Action? ProfilesChanged;
    public event Action? SettingsChanged;
    public event Action? AvatarsChanged;
    public event Action<Notice>? NoticeRaised;

    public TelemetryFrame? Frame
    {
        get
        {
            var frame = Volatile.Read(ref _frame);
            if (frame == null || Environment.TickCount64 - Interlocked.Read(ref _frameAt) > FrameStaleMs)
            {
                return null;
            }
            return frame;
        }
    }

    public ChannelDescriptor? Channel(string name) => _channelsByName.GetValueOrDefault(name);

    public string AvatarName(string avatarId)
    {
        if (avatarId == Status.CurrentAvatarId && Status.CurrentAvatarName.Length > 0)
        {
            return Status.CurrentAvatarName;
        }
        var known = Avatars.KnownAvatars.FirstOrDefault(a => a.Id == avatarId);
        if (known is { Name.Length: > 0 })
        {
            return known.Name;
        }
        var label = Avatars.Bindings.FirstOrDefault(b => b.AvatarId == avatarId)?.DisplayLabel;
        return string.IsNullOrWhiteSpace(label) ? Labels.ShortId(avatarId) : label;
    }

    public static string DaemonPath => Path.Combine(AppContext.BaseDirectory, DaemonExeName);

    public void Start(DispatcherQueue ui)
    {
        _ui = ui;
        _pollTimer = ui.CreateTimer();
        _pollTimer.Interval = TimeSpan.FromSeconds(1);
        _pollTimer.Tick += (_, _) => _ = PollStatusAsync();
        _pollTimer.Start();
        _ = RunAsync();
    }

    public void Stop()
    {
        _life.Cancel();
        _pollTimer?.Stop();
        _client?.Close();
    }

    public bool LaunchCore()
    {
        if (!File.Exists(DaemonPath))
        {
            return false;
        }
        try
        {
            Process.Start(new ProcessStartInfo(DaemonPath)
            {
                UseShellExecute = false,
                WorkingDirectory = AppContext.BaseDirectory,
            })?.Dispose();
        }
        catch (Exception)
        {
            return false;
        }
        _launchDeadline = DateTime.UtcNow + LaunchGrace;
        SetLink(CoreLink.Connecting);
        return true;
    }

    async Task RunAsync()
    {
        while (!_life.IsCancellationRequested)
        {
            CoreClient? client = null;
            try
            {
                client = await CoreClient.ConnectAsync(400, _life.Token);
            }
            catch (OperationCanceledException)
            {
                return;
            }
            catch (Exception)
            {
            }

            if (client == null)
            {
                if (!_autoLaunchTried)
                {
                    _autoLaunchTried = true;
                    LaunchCore();
                }
                SetLink(DateTime.UtcNow < _launchDeadline ? CoreLink.Connecting : CoreLink.Offline);
                try
                {
                    await Task.Delay(700, _life.Token);
                }
                catch (OperationCanceledException)
                {
                    return;
                }
                continue;
            }

            _autoLaunchTried = true;
            var closed = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            client.Disconnected += () => closed.TrySetResult();
            client.EventReceived += OnServerEvent;
            client.Start();
            _client = client;
            _telemetryOn = false;

            try
            {
                await LoadAllAsync(client);
                SetLink(CoreLink.Online);
                UpdateTelemetry();
            }
            catch (Exception)
            {
                client.Close();
            }

            await closed.Task;
            _client = null;
            _telemetryOn = false;
            Volatile.Write(ref _frame, null);
            _launchDeadline = DateTime.MinValue;
            SetLink(CoreLink.Offline);
        }
    }

    async Task LoadAllAsync(CoreClient client)
    {
        var catalog = (await client.CallAsync(new Request { GetChannelCatalog = new() })).ChannelCatalog;
        Channels = catalog.UnifiedChannels.OrderBy(c => c.Id).ToList();
        _channelsByName = Channels.ToDictionary(c => c.Name);
        Status = (await client.CallAsync(new Request { GetDaemonStatus = new() })).DaemonStatus;
        Settings = (await client.CallAsync(new Request { GetAppSettings = new() })).AppSettings;
        Profiles = (await client.CallAsync(new Request { ListProfiles = new() })).ProfileList.Profiles.ToList();
        Avatars = (await client.CallAsync(new Request { ListAvatarBindings = new() })).AvatarBindingList;
        ActiveProfile = (await client.CallAsync(new Request { GetProfile = new() { Id = Status.ActiveProfileId } })).ProfileData;

        CatalogChanged?.Invoke();
        StatusChanged?.Invoke();
        SettingsChanged?.Invoke();
        ProfilesChanged?.Invoke();
        AvatarsChanged?.Invoke();
        ProfileChanged?.Invoke();
    }

    void SetLink(CoreLink link)
    {
        if (Link == link)
        {
            return;
        }
        Link = link;
        LinkChanged?.Invoke();
    }

    void OnServerEvent(ServerEvent ev)
    {
        switch (ev.PayloadCase)
        {
            case ServerEvent.PayloadOneofCase.Telemetry:
                Volatile.Write(ref _frame, ev.Telemetry);
                Interlocked.Exchange(ref _frameAt, Environment.TickCount64);
                break;
            case ServerEvent.PayloadOneofCase.StateChanged:
                var changed = ev.StateChanged;
                _ui?.TryEnqueue(() => OnStateChanged(changed));
                break;
        }
    }

    void OnStateChanged(StateChangedEvent ev)
    {
        if (!IsOnline)
        {
            return;
        }
        if (ev.Status != null)
        {
            ApplyStatus(ev.Status);
        }
        switch (ev.Kind)
        {
            case StateChangeKind.StateChangeProfile:
                _ = RefreshProfilesAsync();
                _ = ReloadActiveProfileAsync();
                break;
            case StateChangeKind.StateChangeVrchatAvatar:
                _ = RefreshAvatarsAsync();
                break;
            case StateChangeKind.StateChangeWarning:
                NoticeRaised?.Invoke(new Notice(InfoBarSeverity.Warning, string.Empty, ev.Message));
                break;
        }
    }

    void ApplyStatus(DaemonStatus status)
    {
        Status = status;
        StatusChanged?.Invoke();
        if (ActiveProfile == null || ActiveProfile.Id != status.ActiveProfileId)
        {
            _ = ReloadActiveProfileAsync();
            _ = RefreshProfilesAsync();
        }
    }

    async Task PollStatusAsync()
    {
        if (_polling || _client == null || !IsOnline)
        {
            return;
        }
        _polling = true;
        try
        {
            var resp = await _client.CallAsync(new Request { GetDaemonStatus = new() });
            ApplyStatus(resp.DaemonStatus);
        }
        catch (CoreException)
        {
        }
        finally
        {
            _polling = false;
        }
    }

    public async Task<Response?> TryCallAsync(Request request)
    {
        try
        {
            return await CallAsync(request);
        }
        catch (CoreException e)
        {
            if (e.Code != "DISCONNECTED")
            {
                NoticeRaised?.Invoke(new Notice(InfoBarSeverity.Error, Labels.Error(e.Code), e.Message));
            }
            return null;
        }
    }

    public Task<Response> CallAsync(Request request)
    {
        var client = _client;
        if (client == null || !IsOnline)
        {
            throw new CoreException("DISCONNECTED", string.Empty);
        }
        return client.CallAsync(request);
    }

    public void Raise(Notice notice) => NoticeRaised?.Invoke(notice);

    public void ApplyProfileData(ProfileData profile)
    {
        if (profile.Id != Status.ActiveProfileId && profile.Id != ActiveProfile?.Id)
        {
            return;
        }
        ActiveProfile = profile;
        ProfileChanged?.Invoke();
    }

    public void ApplySettings(AppSettingsData settings)
    {
        Settings = settings;
        SettingsChanged?.Invoke();
    }

    public async Task ReloadActiveProfileAsync()
    {
        if (_reloadingProfile)
        {
            _reloadAgain = true;
            return;
        }
        _reloadingProfile = true;
        try
        {
            do
            {
                _reloadAgain = false;
                var resp = await TryQuietAsync(new Request { GetProfile = new() { Id = Status.ActiveProfileId } });
                if (resp != null)
                {
                    ActiveProfile = resp.ProfileData;
                    ProfileChanged?.Invoke();
                }
            }
            while (_reloadAgain);
        }
        finally
        {
            _reloadingProfile = false;
        }
    }

    public async Task RefreshProfilesAsync()
    {
        var resp = await TryQuietAsync(new Request { ListProfiles = new() });
        if (resp != null)
        {
            Profiles = resp.ProfileList.Profiles.ToList();
            ProfilesChanged?.Invoke();
        }
    }

    public async Task RefreshAvatarsAsync()
    {
        var resp = await TryQuietAsync(new Request { ListAvatarBindings = new() });
        if (resp != null)
        {
            Avatars = resp.AvatarBindingList;
            AvatarsChanged?.Invoke();
        }
    }

    public async Task RefreshSettingsAsync()
    {
        var resp = await TryQuietAsync(new Request { GetAppSettings = new() });
        if (resp != null)
        {
            ApplySettings(resp.AppSettings);
        }
    }

    public async Task RefreshStatusAsync()
    {
        var resp = await TryQuietAsync(new Request { GetDaemonStatus = new() });
        if (resp != null)
        {
            ApplyStatus(resp.DaemonStatus);
        }
    }

    async Task<Response?> TryQuietAsync(Request request)
    {
        try
        {
            return await CallAsync(request);
        }
        catch (CoreException)
        {
            return null;
        }
    }

    public IDisposable DemandTelemetry()
    {
        _telemetryDemand++;
        UpdateTelemetry();
        return new Releaser(() =>
        {
            _telemetryDemand--;
            UpdateTelemetry();
        });
    }

    public void SetWindowVisible(bool visible)
    {
        _windowVisible = visible;
        UpdateTelemetry();
    }

    async void UpdateTelemetry()
    {
        var want = IsOnline && _windowVisible && _telemetryDemand > 0;
        if (want == _telemetryOn || _client == null)
        {
            return;
        }
        _telemetryOn = want;
        try
        {
            await _client.CallAsync(new Request
            {
                SetTelemetrySubscription = new()
                {
                    Enabled = want,
                    TargetHz = TelemetryHz,
                    IncludeRawBs = false,
                    IncludeUe = true,
                },
            });
        }
        catch (CoreException)
        {
            _telemetryOn = !want;
        }
        if (!want)
        {
            Volatile.Write(ref _frame, null);
        }
    }

    sealed class Releaser(Action release) : IDisposable
    {
        Action? _release = release;

        public void Dispose()
        {
            _release?.Invoke();
            _release = null;
        }
    }
}
