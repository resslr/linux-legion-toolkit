# Contributing

Reports from other laptops are the most useful contribution right now, because only one model has been
tested.

## Report a laptop or a problem

- **Something does not work:** open an issue with the bug report form. It asks for everything that is
  needed.
- **You tried another laptop:** open Settings in the app and choose "Create report". Paste it into the
  laptop report form, and say what works and what does not.

Read what you paste before you post it and remove anything private.

## Change the code

1. Read [docs/development.md](docs/development.md). It has the parts of the project, its rules and
   how to build it.
2. Make one change at a time, with a test for it.
3. Run the checks:

   ```sh
   cargo fmt --check
   cargo clippy --all-targets
   cargo test
   cd gui && QT_QPA_PLATFORM=offscreen python3 -m unittest
   ```

   GitHub runs them again for each pull request, also with the oldest supported Rust.

4. Write commit messages as [conventional commits](https://www.conventionalcommits.org), for example
   `fix(agent): wait until the mouse rests before turning displays off`.
5. Describe in the pull request what changes for the user and on which hardware you tried it.

The most important rules:

- **Never write a value to the hardware that Lenovo or Lenovo Legion Toolkit does not use.** Wrong fan
  writes can overheat a laptop.
- Read back what you changed, and report a value you do not know instead of guessing.
- Code has no comments. What a reader must know goes in [docs](docs).
- The interface uses short, plain sentences and icons, never emojis, and works with the keyboard.

## License

You keep the copyright on your contribution and publish it under the
[GNU General Public License, version 3](LICENSE), like the rest of the project.
