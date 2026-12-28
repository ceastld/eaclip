using System.IO;
using System.IO.Pipes;
using System.Runtime.InteropServices;
using System.Security.Principal;
using System.Text;
using Microsoft.Win32.SafeHandles;
using Newtonsoft.Json;
using Newtonsoft.Json.Linq;

namespace EaClip.Quicker.Rpc;

/// <summary>Receives explicit favorite launches only. Never advertises general callback support.</summary>
internal sealed class ActionPipe(
    string pipeName,
    Func<int, bool> trustedServer,
    Func<string, string, CancellationToken, Task> invoke) : IDisposable
{
    private readonly CancellationTokenSource stop = new();
    private int state; // 0 = new, 1 = started, 2 = disposed
    // Keep one slot even across reconnects. An uncooperative action must not grow a queue.
    private Task<bool> running = Task.FromResult(true);

    [DllImport("kernel32.dll")]
    private static extern bool GetNamedPipeServerProcessId(SafePipeHandle pipe, out int pid);

    public void Start()
    {
        if (Interlocked.CompareExchange(ref state, 1, 0) == 0)
            _ = Task.Run(ConnectAsync);
    }

    public void Dispose()
    {
        if (Interlocked.Exchange(ref state, 2) == 1)
            _ = Task.Run(() => stop.Cancel());
    }

    private async Task ConnectAsync()
    {
        while (Volatile.Read(ref state) == 1)
        {
            try
            {
                using var pipe = new NamedPipeClientStream(".", pipeName, PipeDirection.InOut,
                    PipeOptions.Asynchronous, TokenImpersonationLevel.Identification);
                await pipe.ConnectAsync(500, stop.Token);
                using var close = stop.Token.Register(pipe.Dispose);
                if (GetNamedPipeServerProcessId(pipe.SafePipeHandle, out int pid) && pid > 0 && trustedServer(pid))
                    await ListenAsync(pipe);
            }
            catch (Exception)
            {
                // A failed check, malformed frame or broken pipe ends this session. No replay.
            }
            try { await Task.Delay(1000, stop.Token); }
            catch (OperationCanceledException) { break; }
        }
    }

    private async Task ListenAsync(Stream pipe)
    {
        long lastId = 0, activeId = 0;
        CancellationTokenSource? active = null;
        try
        {
            var next = ReadAsync(pipe);
            while (Volatile.Read(ref state) == 1)
            {
                // Keep reading cancels and disconnects while the delegate runs. Only this loop writes.
                if (active != null && await Task.WhenAny(running, next) == running)
                {
                    if (!active.IsCancellationRequested)
                        await ReplyAsync(pipe, activeId, await running ? null : "remote_error");
                    active.Dispose();
                    active = null;
                    continue;
                }

                var message = await next;
                if (message["Version"]?.Type != JTokenType.Integer || (int?)message["Version"] != 1 ||
                    message["Id"]?.Type != JTokenType.Integer || (long?)message["Id"] is not long id || id <= 0)
                    throw new InvalidDataException();

                if ((string?)message["Type"] == "cancel")
                {
                    if (id == activeId) active?.Cancel();
                }
                else if ((string?)message["Type"] != "request")
                    throw new InvalidDataException();
                else if (id > lastId)
                {
                    // The host assigns monotonically increasing IDs per connection.
                    lastId = id;
                    if ((string?)message["Method"] != "quicker.invokeAction")
                        await ReplyAsync(pipe, id, "method_not_found");
                    else if (message["Payload"] is not JObject payload ||
                        payload["ActionId"]?.Type != JTokenType.String ||
                        string.IsNullOrWhiteSpace((string?)payload["ActionId"]) ||
                        payload["QuickerInParams"]?.Type != JTokenType.String)
                        await ReplyAsync(pipe, id, "invalid_params");
                    else if (active != null || !running.IsCompleted)
                        await ReplyAsync(pipe, id, "busy");
                    else
                    {
                        activeId = id;
                        active = new CancellationTokenSource(2000);
                        var token = active.Token;
                        var actionId = (string)payload["ActionId"]!;
                        var parameters = (string)payload["QuickerInParams"]!;
                        running = Task.Run(async () =>
                        {
                            try
                            {
                                if (Volatile.Read(ref state) != 1 || token.IsCancellationRequested) return false;
                                await invoke(actionId, parameters, token);
                                return true;
                            }
                            catch (Exception) { return false; }
                        });
                    }
                }
                next = ReadAsync(pipe);
            }
        }
        finally
        {
            active?.Cancel();
            active?.Dispose();
        }
    }

    // PipeRpcMessage v1: little-endian length followed by UTF-8 JSON.
    private async Task<JObject> ReadAsync(Stream pipe)
    {
        var header = new byte[4];
        if (await pipe.ReadAsync(header, 0, 1, stop.Token) == 0) throw new EndOfStreamException();
        using var timeout = CancellationTokenSource.CreateLinkedTokenSource(stop.Token);
        timeout.CancelAfter(2000);
        await FillAsync(pipe, header, 1, timeout.Token);
        var length = BitConverter.ToInt32(header, 0);
        if (length <= 0 || length > 64 * 1024 * 1024) throw new InvalidDataException();
        var bytes = new byte[length];
        await FillAsync(pipe, bytes, 0, timeout.Token);
        using var reader = new JsonTextReader(new StringReader(new UTF8Encoding(false, true).GetString(bytes)))
        {
            DateParseHandling = DateParseHandling.None,
            MaxDepth = 8
        };
        var message = JObject.Load(reader, new JsonLoadSettings { DuplicatePropertyNameHandling = DuplicatePropertyNameHandling.Error });
        if (reader.Read()) throw new InvalidDataException();
        return message;
    }

    private static async Task FillAsync(Stream pipe, byte[] buffer, int offset, CancellationToken token)
    {
        while (offset < buffer.Length)
        {
            int read = await pipe.ReadAsync(buffer, offset, buffer.Length - offset, token);
            if (read == 0) throw new EndOfStreamException();
            offset += read;
        }
    }

    private async Task ReplyAsync(Stream pipe, long id, string? error)
    {
        var reply = new JObject { ["Version"] = 1, ["Type"] = error == null ? "response" : "error", ["Id"] = id };
        if (error != null) reply["ErrorCode"] = error;
        // The two hosts ship different Newtonsoft.Json patch versions with
        // the same assembly identity. Use the API shared by both.
        var bytes = Encoding.UTF8.GetBytes(JsonConvert.SerializeObject(reply, Formatting.None));
        using var timeout = CancellationTokenSource.CreateLinkedTokenSource(stop.Token);
        timeout.CancelAfter(350);
        await pipe.WriteAsync(BitConverter.GetBytes(bytes.Length), 0, 4, timeout.Token);
        await pipe.WriteAsync(bytes, 0, bytes.Length, timeout.Token);
    }
}
