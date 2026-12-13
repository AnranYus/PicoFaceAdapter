using Microsoft.UI.Dispatching;
using PicoFaceAdapter.Ipc.Proto;

namespace PicoFaceAdapter.UI.Core;

public sealed class EditCommitter
{
    readonly CoreSession _session;
    readonly DispatcherQueueTimer _persistTimer;
    readonly bool _live;
    readonly Action<Response> _onResponse;
    Func<bool, Request>? _build;
    bool _inFlight;
    bool _dirty;
    bool _persistPending;
    bool _persistDue;

    public EditCommitter(CoreSession session, DispatcherQueue ui, TimeSpan persistDelay, bool live, Action<Response> onResponse)
    {
        _session = session;
        _live = live;
        _onResponse = onResponse;
        _persistTimer = ui.CreateTimer();
        _persistTimer.Interval = persistDelay;
        _persistTimer.IsRepeating = false;
        _persistTimer.Tick += (_, _) =>
        {
            _persistDue = true;
            _ = PumpAsync();
        };
    }

    public bool IsBusy => _inFlight || _dirty || _persistPending;

    public event Action? Settled;

    public void Push(Func<bool, Request> build)
    {
        _build = build;
        _persistPending = true;
        _persistDue = false;
        _persistTimer.Stop();
        _persistTimer.Start();
        if (_live)
        {
            _dirty = true;
            _ = PumpAsync();
        }
    }

    public void Flush()
    {
        if (!_persistPending)
        {
            return;
        }
        _persistTimer.Stop();
        _persistDue = true;
        _ = PumpAsync();
    }

    async Task PumpAsync()
    {
        if (_inFlight)
        {
            return;
        }
        _inFlight = true;
        try
        {
            while (_build != null)
            {
                bool persist;
                if (_dirty)
                {
                    _dirty = false;
                    persist = false;
                }
                else if (_persistDue)
                {
                    _persistDue = false;
                    _persistPending = false;
                    persist = true;
                }
                else
                {
                    break;
                }
                var resp = await _session.TryCallAsync(_build(persist));
                if (resp != null)
                {
                    _onResponse(resp);
                }
            }
        }
        finally
        {
            _inFlight = false;
        }
        if (!IsBusy)
        {
            Settled?.Invoke();
        }
    }
}
