using System;
using System.IO;
using ScanMaster.Core.Net;

namespace ScanMaster.Tests;

public class EncryptedArtifactStoreTests
{
    [Fact]
    public void WriteText_StoresEncryptedPayload_AndRoundTrips()
    {
        var path = Path.Combine(Path.GetTempPath(), $"sm_art_{Guid.NewGuid():N}.txt");
        const string purpose = "unit-test-artifacts";
        const string secret = "Top secret debug content";

        try
        {
            EncryptedArtifactStore.WriteText(path, secret, purpose);

            Assert.True(File.Exists(path));
            var raw = File.ReadAllText(path);
            Assert.StartsWith("enc:v1:", raw, StringComparison.Ordinal);
            Assert.DoesNotContain(secret, raw, StringComparison.Ordinal);

            var ok = EncryptedArtifactStore.TryReadText(path, purpose, out var recovered);
            Assert.True(ok);
            Assert.Equal(secret, recovered);
        }
        finally
        {
            try { if (File.Exists(path)) File.Delete(path); } catch { }
        }
    }

    [Fact]
    public void TryReadText_MigratesLegacyPlaintext_WhenEnabled()
    {
        var path = Path.Combine(Path.GetTempPath(), $"sm_art_{Guid.NewGuid():N}.txt");
        const string purpose = "unit-test-artifacts";
        const string legacy = "legacy plaintext artifact";

        try
        {
            File.WriteAllText(path, legacy);

            var ok = EncryptedArtifactStore.TryReadText(path, purpose, out var recovered,
                migrateLegacyPlaintext: true);

            Assert.True(ok);
            Assert.Equal(legacy, recovered);

            var raw = File.ReadAllText(path);
            Assert.StartsWith("enc:v1:", raw, StringComparison.Ordinal);
            Assert.DoesNotContain(legacy, raw, StringComparison.Ordinal);
        }
        finally
        {
            try { if (File.Exists(path)) File.Delete(path); } catch { }
        }
    }
}
