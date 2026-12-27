# Contributing to Collet

Bug reports, ideas and code are welcome. Collet is before 1.0, so things still move.

## Reporting a problem or an idea

The easiest way is **Help > Report a problem** in Collet. It shows you what it sends before it
sends it. You can also [open an issue](https://github.com/omerk83/Collet/issues/new/choose).
Report a security problem privately, as [SECURITY.md](SECURITY.md) says.

## Changing the code

Open an issue before a large change, so that we agree on the approach first.

[docs/building.md](docs/building.md) says how to build. The workspace builds with Rust alone,
using a test kernel; the geometry tests need OpenCASCADE. Before you open a pull request, run

    cargo xtask check

It runs the format, lint, test and repository checks and prints what failed. Say in the pull
request what you ran it on, and whether OpenCASCADE was set up.

A few rules keep the program sound ([docs/architecture.md](docs/architecture.md) explains them):

- Every change to a document goes through a command in the registry.
- A reference to geometry is a name or a query, never an index or the nearest match.
- Only `collet-kernel-occt` contains C++ or OpenCASCADE types.
- A new feature type or naming rule comes with a case in `corpus/`.
- A geometry test checks volume, face classes and validity against closed forms.
- The interface does what SolidWorks does, unless there is a reason not to.

A new dependency needs a licence on the allow-list (`cargo xtask licenses --check`) and a row
in [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md), in the same commit. No GPL or AGPL code
is linked into the program.

## Licence

Collet is under [Apache-2.0](LICENSE). As section 5 of that licence says, what you submit for
inclusion is under the same terms, unless you state otherwise. Send only work you have the
right to send.
