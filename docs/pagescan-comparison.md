# ScanMaster's scanning compared with PageScan

2026-12-19. PageScan is github.com/PneumaSolutions/pagescan, MIT, version 0.1.2 (15 December 2026).

This comparison comes from reading both sets of code. PageScan was not built or run, and nothing was scanned, so
there are no speed or reliability measurements.

## Recommendation

Do not replace ScanMaster's scanning layer with PageScan. Borrow four behaviours and write them in our own code.

## Why not swap

- ScanMaster has things PageScan does not: TWAIN, its own network (eSCL) scanning with no Windows driver needed,
  black-and-white mode, brightness and contrast.
- PageScan says it has not tested document feeders, two-sided scanning or cancelling on Windows hardware, or any
  USB scanner. Its Windows testing was one HP network printer.
- It uses version 0.101 of the `windows` library and ScanMaster uses 0.62, so both would be built into the program.
- It is new: the repository is four weeks old.

## What PageScan does better

1. **A jam in the middle of a feeder batch is reported.** PageScan returns the pages it has, and the error.
   ScanMaster treats any error after the first page as "the feeder is empty", for Windows (WIA) and network
   scanners alike, and says "Feeder scan complete". A jam, open cover or lost connection on page 5 of 20 looks
   like success (`scanner.rs`, `scan_pages`; `scan_escl.rs`, `scan_job_pages`). This is the important one.
2. **A busy scanner is retried.** PageScan tries again for about 15 seconds. ScanMaster reports "busy" at once.
3. **A hung driver is given up on.** PageScan stops waiting 30 seconds after a timeout or a cancel. In ScanMaster,
   Cancel on a Windows scanner only takes effect between pages, and a driver that never returns never ends.
4. **Windows errors are put into words.** ScanMaster shows the driver's raw error, except for an empty feeder. It
   has a table of messages that nothing uses, and four of its codes are wrong: paper jam, cover open, warming up
   and feeder empty (`scanner.rs`, `wia_consts`). PageScan's table has the correct ones for jam (0x80210002),
   empty (0x80210003) and cover open (0x80210016).

## Also worth knowing

- PageScan's Windows code uses the driver interface directly and takes a whole feeder batch in one transfer through
  WIA 2.0. ScanMaster uses the scripting interface and reconnects for every sheet.
- PageScan asks a network printer whether its feeder is empty before scanning, because Windows' network driver
  scans the glass instead and reports success. Whether ScanMaster's Windows route has the same problem was not tested.
- PageScan can take pictures with document cameras such as the PEARL. ScanMaster's camera capture uses a different
  Windows interface; whether it sees a PEARL was not tested.

## Suggested work, in order

1. Report feeder failures, with the number of pages kept (items 1 and 4 together).
2. Retry while the scanner is busy.
3. A time limit on Windows driver calls. This needs the most care.
