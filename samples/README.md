# Samples

Scripts that make small projects to try the application with. Each is a list of commands
(see `collet-cli run`); the first one creates the part.

    collet-cli new plate
    collet-cli run samples/plate.json --project plate
    collet plate

- `tutorial-*.json`: the finished parts of [the tutorials](../docs/tutorials/README.md).
- `plate.json`: a plate with two parameters (`width`, `thickness`), a fillet on its corners
  and a hole. Made from the naming corpus case `corpus/plate` without its checks.
