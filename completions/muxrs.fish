complete -c muxrs -s c -l config -d 'Path to a specific configuration file (muxrs.json)' -r
complete -c muxrs -l completions -d 'Generate shell completions and exit' -r
complete -c muxrs -s g -l no-git -d 'Disable git mode (default: git mode is enabled)'
complete -c muxrs -s d -l debug -d 'Enable debug logging (shows INFO-level messages)'
complete -c muxrs -s f -l no-fallback -d 'Disable fallback to the default config in XDG_CONFIG_HOME'
complete -c muxrs -s a -l no-attach -d 'Don\'t attach to the tmux session after creation'
complete -c muxrs -s v -l verify -d 'Verify config file validity without creating a session'
complete -c muxrs -s p -l populate -d 'Populate a config file with default values'
complete -c muxrs -s h -l help -d 'Print help (see more with \'--help\')'
complete -c muxrs -s V -l version -d 'Print version'
