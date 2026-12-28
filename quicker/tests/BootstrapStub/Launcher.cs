using Quicker.Public.Interfaces;

namespace Quicker.Public.Interfaces
{
    public interface IActionContext
    {
        void Record(string command, bool useParam, bool sent, string host);
    }
}

namespace IntelliTools
{
    public static class Launcher
    {
        public static void RunRustWithInstallFromAction(IActionContext context, string command,
            bool useParam, bool sent, string host) => context.Record(command, useParam, sent, host);
    }
}
