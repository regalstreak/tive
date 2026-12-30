# Security

## If you find a hole

Please tell us before you tell others: on GitHub, under **Security**, **Report a vulnerability**. Say what one can do with it
and how to try it. You get an answer within a week. There is no money for it, but thanks by name if you like.

Please do not try things out on computers, relays or accounts of other people.

## What Tive holds against, and what not

- **Who can connect.** The bridge listens on `127.0.0.1` only, and asks everyone for a token. Websites are refused. Phones and other
  computers get in by a code that works once, for five minutes, and then by a key of their own. One that is removed is cut off at once, and one can be let in
  only to look, or only to chat.
- **In between.** Everything between your devices is encrypted from end to end, whichever way it takes; relays see addresses and
  amounts. The keys are agreed on in two ways at once, one of which is meant to hold against quantum computers (X25519 and
  ML-KEM-768). A device from before that was built in still connects, with the first way alone. By `ssh`, it is what your `ssh` does.
- **Projects of strangers** run nothing before you say that you trust their folder.
- **Agents** are held to the access you choose, and are asked about before they type in your terminals, use your browser, or go to another
  computer. This stops mistakes, and pages that talk an agent into something. It is **not a sandbox**: an agent that may run
  commands is a program of yours, and one that means harm can get around it. Use a container or another user for that.
- **Saying yes is for you.** Every program of yours can read the token of the bridge, agents too. So the bridge looks which program is at
  the other end of a connection. Answers to questions, more access for a chat, allowing a plugin and giving a secret are only taken from
  the app or a paired device. Who may come in, accounts and settings are also taken from a `tive` that you type. Neither is taken from
  anything that an agent of Tive started, whatever name it goes by, nor from an app that a script drives by `TIVE_KEYS`. An agent that
  leaves out in which chat it is, or names another one, is asked about in its own chat all the same.
- **What this does not keep out.** Agents run as the same user as you do, and there is no wall between programs of one user. One that means
  harm and may run commands can still: change the files of Tive (`~/.tivecode`, where it says which plugins and devices are allowed) or
  Tive itself; end the bridge and start one of its own; cut itself loose from the agent, clear its environment and pass for the app under its name;
  use the keyboard and the mouse, if macOS lets it; or type in your terminals, once you allowed that. To keep these out, run the agent as another user, in a container or on another computer,
  or with its own sandbox, which keeps it from the network and from your files.
- **Whoever has your phone, unlocked, has your computer**: it can open a terminal. There is a lock for the app, in its settings.
- **Other programs of yours on the same computer** can read the token, as they can read all your files. They can look and act, but not
  say yes for you, within the same limits. For a program of your own that should connect, make a key: `tive guest add`.

`docs/NETWORK.md` lists every address that Tive talks to. `docs/ARCHITECTURE.md` says how all of this is built.
