using System.Buffers.Binary;
using System.Collections.Concurrent;
using System.IO.Pipes;
using Google.Protobuf;
using PicoFaceAdapter.Ipc.Proto;

namespace PicoFaceAdapter.UI.Core;

public sealed class CoreException(string code, string message) : Exception(message)
{
    public string Code { get; } = code;
}

public sealed class CoreClient
{
    public const string PipeName = "pico_face_adapter_ctl";
    const int MaxFrameBytes = 4 * 1024 * 1024;
    static readonly TimeSpan RequestTimeout = TimeSpan.FromSeconds(10);

    readonly NamedPipeClientStream _pipe;
    readonly SemaphoreSlim _writeLock = new(1, 1);
    readonly ConcurrentDictionary<ulong, TaskCompletionSource<Response>> _pending = new();
    readonly CancellationTokenSource _cts = new();
    long _nextId;
    int _closed;

    public event Action<ServerEvent>? EventReceived;
    public event Action? Disconnected;

    CoreClient(NamedPipeClientStream pipe)
    {
        _pipe = pipe;
    }

    public bool IsConnected => Volatile.Read(ref _closed) == 0;

    public static async Task<CoreClient> ConnectAsync(int timeoutMs, CancellationToken ct)
    {
        var pipe = new NamedPipeClientStream(".", PipeName, PipeDirection.InOut, PipeOptions.Asynchronous);
        try
        {
            await pipe.ConnectAsync(timeoutMs, ct).ConfigureAwait(false);
        }
        catch
        {
            await pipe.DisposeAsync().ConfigureAwait(false);
            throw;
        }
        return new CoreClient(pipe);
    }

    public void Start()
    {
        _ = Task.Run(ReadLoopAsync);
    }

    async Task ReadLoopAsync()
    {
        var header = new byte[4];
        try
        {
            while (!_cts.IsCancellationRequested)
            {
                await _pipe.ReadExactlyAsync(header, _cts.Token).ConfigureAwait(false);
                var length = BinaryPrimitives.ReadUInt32LittleEndian(header);
                if (length == 0 || length > MaxFrameBytes)
                {
                    break;
                }
                var body = new byte[length];
                await _pipe.ReadExactlyAsync(body, _cts.Token).ConfigureAwait(false);
                var envelope = IpcEnvelope.Parser.ParseFrom(body);
                switch (envelope.BodyCase)
                {
                    case IpcEnvelope.BodyOneofCase.Response:
                        if (_pending.TryRemove(envelope.RequestId, out var waiter))
                        {
                            waiter.TrySetResult(envelope.Response);
                        }
                        break;
                    case IpcEnvelope.BodyOneofCase.Event:
                        EventReceived?.Invoke(envelope.Event);
                        break;
                }
            }
        }
        catch (Exception)
        {
        }
        finally
        {
            Close();
        }
    }

    public async Task<Response> CallAsync(Request request, CancellationToken ct = default)
    {
        if (!IsConnected)
        {
            throw new CoreException("DISCONNECTED", string.Empty);
        }
        var id = (ulong)Interlocked.Increment(ref _nextId);
        var waiter = new TaskCompletionSource<Response>(TaskCreationOptions.RunContinuationsAsynchronously);
        _pending[id] = waiter;

        var body = new IpcEnvelope { RequestId = id, Request = request }.ToByteArray();
        var frame = new byte[4 + body.Length];
        BinaryPrimitives.WriteUInt32LittleEndian(frame, (uint)body.Length);
        body.CopyTo(frame, 4);

        await _writeLock.WaitAsync(ct).ConfigureAwait(false);
        try
        {
            await _pipe.WriteAsync(frame, ct).ConfigureAwait(false);
            await _pipe.FlushAsync(ct).ConfigureAwait(false);
        }
        catch (Exception)
        {
            _pending.TryRemove(id, out _);
            Close();
            throw new CoreException("DISCONNECTED", string.Empty);
        }
        finally
        {
            _writeLock.Release();
        }

        Response response;
        try
        {
            response = await waiter.Task.WaitAsync(RequestTimeout, ct).ConfigureAwait(false);
        }
        catch (TimeoutException)
        {
            _pending.TryRemove(id, out _);
            throw new CoreException("TIMEOUT", string.Empty);
        }
        if (!response.Ok)
        {
            throw new CoreException(response.ErrorCode, response.ErrorMessage);
        }
        return response;
    }

    public void Close()
    {
        if (Interlocked.Exchange(ref _closed, 1) != 0)
        {
            return;
        }
        _cts.Cancel();
        foreach (var key in _pending.Keys)
        {
            if (_pending.TryRemove(key, out var waiter))
            {
                waiter.TrySetException(new CoreException("DISCONNECTED", string.Empty));
            }
        }
        _pipe.Dispose();
        Disconnected?.Invoke();
    }
}
