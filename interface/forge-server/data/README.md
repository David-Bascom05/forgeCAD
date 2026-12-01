# forge-server data

`breached-15plus.txt`: the passwords of 15 or more characters in SecLists'
`Passwords/Common-Credentials/Pwdb_top-1000000.txt`
(https://github.com/danielmiessler/SecLists, MIT License, Copyright (c) 2018 Daniel Miessler),
fetched 2026-11-30, carriage returns removed, sorted, duplicates removed. Shorter entries are left
out: the password policy refuses anything under 15 characters anyway (accounts.rs). A password
on this list, or its lower case, is refused.
