using Microsoft.UI.Dispatching;
using PicoFaceAdapter.Ipc.Proto;

namespace PicoFaceAdapter.UI.Core;

public sealed class SettingsEditor
{
    readonly CoreSession _session;
    readonly EditCommitter _committer;
    bool _answered = true;

    public SettingsEditor(CoreSession session, DispatcherQueue ui)
    {
        _session = session;
        _committer = new EditCommitter(session, ui, TimeSpan.FromMilliseconds(350), false, r =>
        {
            if (r.AppSettings != null)
            {
                _answered = true;
            }
        });
        _committer.Settled += () =>
        {
            if (!_answered)
            {
                _ = _session.RefreshSettingsAsync();
            }
        };
    }

    public void Edit(Action<AppSettingsData> change)
    {
        var settings = _session.Settings.Clone();
        change(settings);
        if (!string.IsNullOrEmpty(_session.Status.ActiveProfileId))
        {
            settings.DefaultProfileId = _session.Status.ActiveProfileId;
        }
        _answered = false;
        var snapshot = settings.Clone();
        _committer.Push(_ => new Request { SaveAppSettings = new SaveAppSettingsReq { Settings = snapshot.Clone() } });
        _session.ApplySettings(settings);
    }

    public void Flush() => _committer.Flush();
}
