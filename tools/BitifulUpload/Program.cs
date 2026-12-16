using Amazon.S3;
using Amazon.S3.Model;

namespace BitifulUpload;

internal static class Program
{
    private sealed record UploadItem(string LocalPath, string RemoteKey);

    private sealed record BitifulConfig(
        string AccessKey,
        string SecretKey,
        string BucketName,
        string EndpointUrl);

    public static async Task<int> Main(string[] args)
    {
        if (args.Length == 0 || args[0] is not ("upload" or "-h" or "--help" or "help"))
        {
            PrintUsage();
            return args.Length == 0 ? 1 : 0;
        }

        if (args[0] is "help" or "-h" or "--help")
        {
            PrintUsage();
            return 0;
        }

        var items = ParseUploadItems(args);
        if (items.Count == 0)
        {
            Console.Error.WriteLine("No --file entries provided.");
            PrintUsage();
            return 1;
        }

        var config = LoadConfig();
        using var client = CreateClient(config);

        var failed = 0;
        foreach (var item in items)
        {
            if (!File.Exists(item.LocalPath))
            {
                Console.Error.WriteLine($"Local file not found: {item.LocalPath}");
                failed++;
                continue;
            }

            var request = new PutObjectRequest
            {
                BucketName = config.BucketName,
                Key = item.RemoteKey,
                FilePath = item.LocalPath,
            };
            var lastReport = System.Diagnostics.Stopwatch.StartNew();
            request.StreamTransferProgress += (_, progress) =>
            {
                if (lastReport.Elapsed < TimeSpan.FromSeconds(30)) return;
                Console.WriteLine($"Sending {item.RemoteKey}: {progress.TransferredBytes}/{progress.TotalBytes} bytes");
                lastReport.Restart();
            };

            try
            {
                await client.PutObjectAsync(request).ConfigureAwait(false);
                Console.WriteLine($"Uploaded: {item.LocalPath} -> s3://{config.BucketName}/{item.RemoteKey}");
            }
            catch (Exception ex)
            {
                Console.Error.WriteLine($"Upload failed: {item.LocalPath} -> {item.RemoteKey}: {ex.Message}");
                failed++;
            }
        }

        return failed == 0 ? 0 : 1;
    }

    private static List<UploadItem> ParseUploadItems(string[] args)
    {
        var items = new List<UploadItem>();
        for (var i = 1; i < args.Length; i++)
        {
            if (args[i] != "--file" || i + 1 >= args.Length)
            {
                continue;
            }

            i++;
            var pair = args[i];
            // Use last colon: Windows paths (D:\...) contain a drive-letter colon.
            var sep = pair.LastIndexOf(':');
            if (sep <= 0 || sep >= pair.Length - 1)
            {
                throw new ArgumentException($"Invalid --file value (expected localPath:remoteKey): {pair}");
            }

            var local = pair[..sep];
            var remote = pair[(sep + 1)..];
            items.Add(new UploadItem(Path.GetFullPath(local), remote.Replace('\\', '/')));
        }

        return items;
    }

    private static BitifulConfig LoadConfig()
    {
        static string Require(string name)
        {
            var value = Environment.GetEnvironmentVariable(name);
            if (string.IsNullOrWhiteSpace(value))
            {
                throw new InvalidOperationException($"Environment variable '{name}' is required.");
            }

            return value.Trim();
        }

        static string Optional(string name, string fallback)
        {
            var value = Environment.GetEnvironmentVariable(name);
            return string.IsNullOrWhiteSpace(value) ? fallback : value.Trim();
        }

        return new BitifulConfig(
            AccessKey: Require("BITIFUL_ACCESS_KEY"),
            SecretKey: Require("BITIFUL_SECRET_KEY"),
            BucketName: Require("BITIFUL_BUCKET_NAME"),
            EndpointUrl: Optional("BITIFUL_ENDPOINT_URL", "https://s3.bitiful.net"));
    }

    private static AmazonS3Client CreateClient(BitifulConfig config)
    {
        var s3Config = new AmazonS3Config
        {
            ServiceURL = config.EndpointUrl,
            ForcePathStyle = true,
            AuthenticationRegion = Environment.GetEnvironmentVariable("BITIFUL_REGION") ?? "us-east-1",
            // A timed-out PUT can already exist remotely. The caller must inspect
            // its complete checksum before choosing to invoke another upload.
            MaxErrorRetry = 0,
        };

        return new AmazonS3Client(config.AccessKey, config.SecretKey, s3Config);
    }

    private static void PrintUsage()
    {
        Console.WriteLine("""
            BitifulUpload — S3-compatible upload (Bitiful OSS)

            Usage:
              dotnet run --project tools/BitifulUpload -- upload --file <localPath>:<remoteKey> [--file ...]

            Environment:
              BITIFUL_ACCESS_KEY      (required)
              BITIFUL_SECRET_KEY      (required)
              BITIFUL_BUCKET_NAME     (required)
              BITIFUL_ENDPOINT_URL    (default https://s3.bitiful.net)
              BITIFUL_REGION          (default us-east-1)
            """);
    }
}
