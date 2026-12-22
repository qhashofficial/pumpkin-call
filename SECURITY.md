# Security

Please report a vulnerability in private: open the **Security** tab of this repository on GitHub and choose **Report a vulnerability**. Do not open a public issue for it.

Only the newest version gets fixes.

These are vulnerabilities:

- An argument, a version name, a downloaded graph or a call map makes pumpkin-codegraph read or write outside its directories, or run a command.
- Text from Pumpkin's source reaches an answer with control or invisible characters, or without its mark as a quote.
- Somebody can publish a graph or a call map on the `data` branch that does not match its commit. Compiling Pumpkin runs its code, which could falsify the call map but nothing else there.

A wrong answer about Pumpkin's code is a bug. Open an issue for that.
