// C# binding of the gamechecker library (P/Invoke). Results are System.Text.Json documents on
// .NET Core 3+/.NET 5+, or raw JSON strings (the *Json methods) everywhere, including Mono.
using System;
using System.Runtime.InteropServices;
using System.Text;

namespace GameCheckerLib
{
    public class GameCheckerException : Exception
    {
        public GameCheckerException(string message) : base(message) { }
    }

    public sealed class GameChecker : IDisposable
    {
        const string Lib = "gamechecker";

        [DllImport(Lib)] static extern IntPtr gamechecker_open(byte[] db, byte[] ra, out IntPtr err);
        [DllImport(Lib)] static extern void gamechecker_close(IntPtr ctx);
        [DllImport(Lib)] static extern IntPtr gamechecker_identify_json(IntPtr ctx, byte[] path, out IntPtr err);
        [DllImport(Lib)] static extern IntPtr gamechecker_artwork_json(IntPtr ctx, byte[] game, out IntPtr err);
        [DllImport(Lib)] static extern IntPtr gamechecker_find_artwork_json(IntPtr ctx, byte[] game, out IntPtr err);
        [DllImport(Lib)] static extern IntPtr gamechecker_system_icons_json(byte[] system, byte[] theme);
        [DllImport(Lib)] static extern IntPtr gamechecker_sources_json(byte[] db, byte[] ra);
        [DllImport(Lib)] static extern int gamechecker_update_available(byte[] source, byte[] db, byte[] ra, out IntPtr err);
        [DllImport(Lib)] static extern int gamechecker_update(byte[] source, byte[] db, byte[] ra, out IntPtr err);
        [DllImport(Lib)] static extern IntPtr gamechecker_list_roms_json(byte[] folder, out IntPtr err);
        [DllImport(Lib)] static extern void gamechecker_string_free(IntPtr s);
        [DllImport(Lib)] static extern IntPtr gamechecker_version();
        [DllImport(Lib)] static extern void gamechecker_set_retroachievements_key(byte[] key);
        [DllImport(Lib)] static extern int gamechecker_has_retroachievements_key();

        IntPtr handle;
        readonly object gate = new object();

        /// <summary>db: libretro's index; ra: RetroAchievements' list; null for the default place.</summary>
        public GameChecker(string db = null, string ra = null)
        {
            handle = gamechecker_open(Utf8(db), Utf8(ra), out IntPtr err);
            Check(err);
        }

        public void Dispose()
        {
            lock (gate)
            {
                if (handle != IntPtr.Zero) gamechecker_close(handle);
                handle = IntPtr.Zero;
            }
            GC.SuppressFinalize(this);
        }

        ~GameChecker() { Dispose(); }

        IntPtr Handle()
        {
            if (handle == IntPtr.Zero) throw new ObjectDisposedException("GameChecker");
            return handle;
        }

        /// <summary>What a file is, as JSON (see include/gamechecker.h for the fields).</summary>
        public string IdentifyJson(string path)
        {
            lock (gate) { IntPtr s = gamechecker_identify_json(Handle(), Utf8(path), out IntPtr err); return Take(s, err); }
        }

        /// <summary>Likely picture addresses for a result (its JSON), without using the network.</summary>
        public string ArtworkJson(string gameJson)
        {
            lock (gate) { IntPtr s = gamechecker_artwork_json(Handle(), Utf8(gameJson), out IntPtr err); return Take(s, err); }
        }

        /// <summary>The pictures that exist, checked with the server.</summary>
        public string FindArtworkJson(string gameJson)
        {
            lock (gate) { IntPtr s = gamechecker_find_artwork_json(Handle(), Utf8(gameJson), out IntPtr err); return Take(s, err); }
        }

#if NETCOREAPP3_0_OR_GREATER
        public System.Text.Json.JsonDocument Identify(string path) => System.Text.Json.JsonDocument.Parse(IdentifyJson(path));
#endif

        public static string SystemIconsJson(string systemId, string theme = "monochrome") =>
            Take(gamechecker_system_icons_json(Utf8(systemId), Utf8(theme)), IntPtr.Zero);

        public static string SourcesJson(string db = null, string ra = null) =>
            Take(gamechecker_sources_json(Utf8(db), Utf8(ra)), IntPtr.Zero);

        /// <summary>true, false, or null if the server does not say.</summary>
        public static bool? UpdateAvailable(string sourceId, string db = null, string ra = null)
        {
            int n = gamechecker_update_available(Utf8(sourceId), Utf8(db), Utf8(ra), out IntPtr err);
            Check(err);
            return n < 0 ? (bool?)null : n == 1;
        }

        /// <summary>Download and convert "libretro", "retroachievements", "retroachievements-hubs" (series
        /// and genres; needs <see cref="SetRetroAchievementsKey"/>), or all (null; the hubs only if a key is set).</summary>
        public static void Update(string sourceId = null, string db = null, string ra = null)
        {
            gamechecker_update(Utf8(sourceId), Utf8(db), Utf8(ra), out IntPtr err);
            Check(err);
        }

        /// <summary>The RetroAchievements web API key (from your RetroAchievements settings page), needed only
        /// to download "retroachievements-hubs". Kept for this process, never saved; null or "" forgets it,
        /// falling back to $GAMECHECKER_RA_KEY.</summary>
        public static void SetRetroAchievementsKey(string key) => gamechecker_set_retroachievements_key(Utf8(key));

        /// <summary>Whether a key is set, here or in $GAMECHECKER_RA_KEY.</summary>
        public static bool HasRetroAchievementsKey => gamechecker_has_retroachievements_key() != 0;

        public static string ListRomsJson(string folder)
        {
            IntPtr s = gamechecker_list_roms_json(Utf8(folder), out IntPtr err);
            return Take(s, err);
        }

        public static string Version => FromUtf8(gamechecker_version());

        static byte[] Utf8(string s)
        {
            if (s == null) return null;
            byte[] b = Encoding.UTF8.GetBytes(s);
            Array.Resize(ref b, b.Length + 1); // NUL
            return b;
        }

        static string FromUtf8(IntPtr p)
        {
            if (p == IntPtr.Zero) return null;
            int n = 0;
            while (Marshal.ReadByte(p, n) != 0) n++;
            byte[] b = new byte[n];
            Marshal.Copy(p, b, 0, n);
            return Encoding.UTF8.GetString(b);
        }

        static void Check(IntPtr err)
        {
            if (err != IntPtr.Zero) throw new GameCheckerException(Take(err, IntPtr.Zero));
        }

        static string Take(IntPtr s, IntPtr err)
        {
            if (err != IntPtr.Zero)
            {
                if (s != IntPtr.Zero) gamechecker_string_free(s);
                Check(err);
            }
            string r = FromUtf8(s);
            if (s != IntPtr.Zero) gamechecker_string_free(s);
            return r;
        }
    }
}
