// Generic model for the Plugin/Addon Manager. Deliberately not tied to
// speech engines — the same descriptor/status shape should work for any
// future downloadable component (dictionaries, OCR packs, etc.), per the
// "must be expandable" requirement this framework was built for.

using System.Collections.Generic;

namespace ScanMaster.Core.Addons;

public enum AddonCategory { SpeechEngine, SpeechVoice }

public enum AddonStatus { Installed, Available, Downloading, Error, NotAvailable }

/// <summary>One file that must be present on disk for an addon to be
/// considered installed. <see cref="Sha256Hex"/> is the pinned hash to
/// enforce; when null, <see cref="Net.DownloadVerifier"/> falls back to the
/// server-advertised (LFS ETag) hash.
///
/// When <see cref="ExtractZipTo"/> is set, <see cref="Url"/> is downloaded
/// as a zip (hashed against <see cref="Sha256Hex"/> as the zip itself, not
/// its contents), then extracted into that subfolder of the addon's root
/// and the temporary zip is deleted. <see cref="RelativePath"/> in that case
/// is not itself downloaded — it must instead name a real file that will
/// exist after extraction, since <see cref="AddonManager.GetStatus"/> and
/// the "already installed, skip" check both key off that path.</summary>
public sealed record AddonFile(string RelativePath, string Url, string? Sha256Hex = null, string? ExtractZipTo = null);

/// <summary>Static description of a downloadable addon. <see cref="RootDir"/>
/// is relative to <c>AppContext.BaseDirectory</c>; every file in
/// <see cref="Files"/> is resolved under it.</summary>
public sealed record AddonDescriptor(
    string Id,
    string DisplayName,
    AddonCategory Category,
    string Description,
    string RootDir,
    IReadOnlyList<AddonFile> Files,
    long EstimatedBytes,
    string? LicenseNote = null);
