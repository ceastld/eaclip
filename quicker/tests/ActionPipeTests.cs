using System.IO.Pipes;
using System.Text;
using EaClip.Quicker.Rpc;
using Newtonsoft.Json;
using Newtonsoft.Json.Linq;

internal static class ActionPipeTests
{
    public static async Task RunAsync(Type? compiledPipe = null)
    {
        var name = "EaClip-test-" + Guid.NewGuid().ToString("N");
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(20));
        var stop = timeout.Token;
        using var server = new NamedPipeServerStream(name, PipeDirection.InOut, 1,
            PipeTransmissionMode.Byte, PipeOptions.Asynchronous | PipeOptions.CurrentUserOnly, 4096, 4096);
        int calls = 0, checks = 0;
        var checking = new TaskCompletionSource<int>(TaskCreationOptions.RunContinuationsAsynchronously);
        using var reject = new ManualResetEventSlim();
        using var started = new SemaphoreSlim(0);
        using var cancelled = new SemaphoreSlim(0);
        const string secret = "参数 🐿\r\n?&  ";
        bool Trust(int pid)
        {
            if (Interlocked.Increment(ref checks) > 1) return pid == Environment.ProcessId;
            checking.SetResult(pid);
            reject.Wait(stop);
            return false;
        }

        async Task Invoke(string id, string parameters, CancellationToken token)
        {
            Interlocked.Increment(ref calls);
            Check(parameters == secret, "Action parameters changed");
            if (id == "fail") throw new InvalidOperationException(secret);
            if (id == "hold")
            {
                started.Release();
                try { await Task.Delay(Timeout.Infinite, token); }
                finally { cancelled.Release(); }
            }
        }

        // Use the packaged implementation when supplied. In particular the V2
        // binary must still work with the V1 host's Newtonsoft.Json version.
        var type = compiledPipe ?? typeof(ActionPipe);
        using var pipe = (IDisposable)Activator.CreateInstance(type, name, (Func<int, bool>)Trust,
            (Func<string, string, CancellationToken, Task>)Invoke)!;
        var start = type.GetMethod("Start")!.CreateDelegate<Action>(pipe);

        async Task WaitForCancellation()
        {
            await cancelled.WaitAsync(stop);
            // The delegate's finally block runs before the pipe's worker exits.
            // A new request is legitimately busy until that worker has finished.
            var worker = type.GetField("running", System.Reflection.BindingFlags.Instance |
                System.Reflection.BindingFlags.NonPublic)!;
            await ((Task)worker.GetValue(pipe)!).WaitAsync(stop);
        }

        async Task Send(long id, string action = "ok", string method = "quicker.invokeAction", bool cancel = false)
        {
            var request = new JObject { ["Version"] = 1, ["Type"] = cancel ? "cancel" : "request", ["Id"] = id };
            if (!cancel)
            {
                request["Method"] = method;
                request["Payload"] = new JObject { ["ActionId"] = action, ["QuickerInParams"] = secret };
            }
            var bytes = Encoding.UTF8.GetBytes(request.ToString(Formatting.None));
            await server.WriteAsync(BitConverter.GetBytes(bytes.Length), stop);
            await server.WriteAsync(bytes.AsMemory(0, 3), stop);
            await server.WriteAsync(bytes.AsMemory(3), stop);
        }

        async Task Expect(long id, string? error = null)
        {
            var header = new byte[4];
            await server.ReadExactlyAsync(header, stop);
            var size = BitConverter.ToInt32(header);
            Check(size is > 0 and < 1024, "Bad reply length");
            var bytes = new byte[size];
            await server.ReadExactlyAsync(bytes, stop);
            var raw = Encoding.UTF8.GetString(bytes);
            var reply = JObject.Parse(raw);
            Check((int?)reply["Version"] == 1 && (long?)reply["Id"] == id, "Unexpected reply");
            Check((string?)reply["Type"] == (error == null ? "response" : "error") &&
                (string?)reply["ErrorCode"] == error, "Unexpected status");
            Check(!raw.Contains("参数"), "Action details leaked");
        }

        start();
        start();
        await server.WaitForConnectionAsync(stop);
        Check(await checking.Task.WaitAsync(stop) == Environment.ProcessId, "Wrong server PID");
        await Send(1);
        reject.Set();
        Check(await server.ReadAsync(new byte[1], stop) == 0 && calls == 0, "Untrusted peer accepted");
        server.Disconnect();
        await server.WaitForConnectionAsync(stop);
        await Send(1, method: "quicker.evaluateExpression");
        await Expect(1, "method_not_found");
        await Send(2, method: "quicker.ping");
        await Expect(2, "method_not_found");
        await Send(3, "");
        await Expect(3, "invalid_params");
        Check(calls == 0, "Unexpected callback");

        await Send(4);
        await Expect(4);
        await Send(4);
        await Send(5, "fail");
        await Expect(5, "remote_error");
        Check(calls == 2, "Request replayed");

        await Send(6, "hold");
        await started.WaitAsync(stop);
        await Send(7);
        await Expect(7, "busy");
        await Send(6, cancel: true);
        await WaitForCancellation();
        await Send(8, method: "quicker.ping");
        await Expect(8, "method_not_found");

        await Send(9, "hold");
        await started.WaitAsync(stop);
        server.Disconnect();
        await WaitForCancellation();
        await server.WaitForConnectionAsync(stop);
        await Send(1);
        await Expect(1);
        Check(checks == 3 && calls == 5, "Reconnect did not start a fresh verified session");
        await Send(2, "hold");
        await started.WaitAsync(stop);
        await WaitForCancellation().WaitAsync(TimeSpan.FromSeconds(5), stop);
        await Send(3, method: "quicker.ping");
        await Expect(3, "method_not_found");
        await Send(4, "hold");
        await started.WaitAsync(stop);
        pipe.Dispose();
        pipe.Dispose();
        await cancelled.WaitAsync(stop);
        Check(await server.ReadAsync(new byte[1], stop) == 0, "Pipe not closed");
    }

    private static void Check(bool value, string reason)
    {
        if (!value) throw new InvalidOperationException(reason);
    }
}
