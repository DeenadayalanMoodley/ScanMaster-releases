// Parses the bundled CHANGELOG.md into structured release entries for the
// in-app Release Notes dialog. Format we expect (from the project's existing
// CHANGELOG):
//
//   ## [2.14.11] - 2026-06-23
//
//   ### Fixed
//
//   - **Title.** Body text continues
//     with hanging indent on the next line.
//   - Next bullet.
//
//   ### Added
//
//   - …
//
//   ---     <- entry separator (also any "## [" starts a new entry)
//
// We are tolerant of a few minor variants seen in the file: dates may sit on
// the line after the version header (`## [2.14.10]\n - 2026-06-23`), section
// headings may use any number of `#`, and bullets may use `-` or `*`.

using System;
using System.Collections.Generic;
using System.IO;
using System.Text.RegularExpressions;

namespace ScanMaster.Core.Help;

public sealed record ChangelogSection(string Heading, IReadOnlyList<string> Bullets);

public sealed record ReleaseEntry(
    string Version,
    string? Date,
    IReadOnlyList<ChangelogSection> Sections);

public static class ChangelogParser
{
    private static readonly Regex VersionLine = new(
        @"^##\s*\[?(?<v>\d+\.\d+\.\d+[A-Za-z0-9.\-]*)\]?\s*(?:[-—]\s*(?<d>\d{4}-\d{2}-\d{2}))?\s*$",
        RegexOptions.Compiled);

    private static readonly Regex DateLine = new(
        @"^\s*[-—]?\s*(?<d>\d{4}-\d{2}-\d{2})\s*$",
        RegexOptions.Compiled);

    private static readonly Regex SectionLine = new(
        @"^###+\s*(?<h>.+?)\s*$",
        RegexOptions.Compiled);

    private static readonly Regex BulletLine = new(
        @"^\s*[-*]\s+(?<t>.*\S)\s*$",
        RegexOptions.Compiled);

    public static IReadOnlyList<ReleaseEntry> Parse(string markdown)
    {
        var releases = new List<ReleaseEntry>();
        if (string.IsNullOrWhiteSpace(markdown)) return releases;

        var lines = markdown.Replace("\r\n", "\n").Split('\n');

        ReleaseEntry? CommitCurrent(string? version, string? date,
            List<ChangelogSection> sections)
        {
            if (version is null) return null;
            return new ReleaseEntry(version, date, sections);
        }

        string? curVersion = null;
        string? curDate    = null;
        var     curSections = new List<ChangelogSection>();
        string?      curSectionHeading = null;
        List<string>? curBullets = null;
        var          curBulletBuffer = new System.Text.StringBuilder();

        void FlushBullet()
        {
            if (curBullets is null) return;
            if (curBulletBuffer.Length == 0) return;
            curBullets.Add(curBulletBuffer.ToString().Trim());
            curBulletBuffer.Clear();
        }

        void FlushSection()
        {
            FlushBullet();
            if (curSectionHeading is not null)
            {
                curSections.Add(new ChangelogSection(curSectionHeading, curBullets ?? new List<string>()));
            }
            curSectionHeading = null;
            curBullets        = null;
        }

        void FlushRelease()
        {
            FlushSection();
            var r = CommitCurrent(curVersion, curDate, new List<ChangelogSection>(curSections));
            if (r is not null) releases.Add(r);
            curVersion = null;
            curDate    = null;
            curSections.Clear();
        }

        for (int i = 0; i < lines.Length; i++)
        {
            var line = lines[i];

            var mVer = VersionLine.Match(line);
            if (mVer.Success)
            {
                FlushRelease();
                curVersion = mVer.Groups["v"].Value;
                curDate    = mVer.Groups["d"].Success ? mVer.Groups["d"].Value : null;
                continue;
            }

            // Standalone date line right after the version header.
            if (curVersion is not null && curDate is null)
            {
                var mDate = DateLine.Match(line);
                if (mDate.Success) { curDate = mDate.Groups["d"].Value; continue; }
            }

            if (curVersion is null) continue;

            var mSec = SectionLine.Match(line);
            if (mSec.Success)
            {
                FlushSection();
                curSectionHeading = mSec.Groups["h"].Value;
                curBullets        = new List<string>();
                continue;
            }

            // Treat "---" or a blank line as a soft boundary (end of bullet, but
            // don't close the section — the next bullet might still belong here).
            if (line.Trim() == "---")
            {
                FlushSection();
                continue;
            }

            if (curBullets is null) continue;

            var mBul = BulletLine.Match(line);
            if (mBul.Success)
            {
                FlushBullet();
                curBulletBuffer.Append(mBul.Groups["t"].Value);
                continue;
            }

            // Continuation line for the current bullet: indented, non-empty,
            // and not a section heading. Join with a single space so the bullet
            // reads naturally.
            if (curBulletBuffer.Length > 0 && line.Length > 0 && char.IsWhiteSpace(line[0]))
            {
                var t = line.Trim();
                if (t.Length > 0) { curBulletBuffer.Append(' ').Append(t); }
            }
            else if (curBulletBuffer.Length > 0 && line.Length == 0)
            {
                // Blank line ends the current bullet.
                FlushBullet();
            }
        }

        FlushRelease();
        return releases;
    }

    public static IReadOnlyList<ReleaseEntry> ParseFile(string path)
    {
        if (!File.Exists(path)) return Array.Empty<ReleaseEntry>();
        return Parse(File.ReadAllText(path));
    }
}
