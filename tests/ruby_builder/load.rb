# Whether this Ruby loads each Marshal dump in a file: one hex dump per line in, "ok" or "!<error class>" per line out.
# `tests/ruby_builder.rs` runs it on every Ruby it is given, to compare with what the builder refuses.
#
#   ruby load.rb <file>
#
# The script is Ruby 1.8 syntax, so every Ruby from 1.8.1 up can run it.

$stdout.sync = true

class A; end
# A `_dump` class whose `_load` hands the string back, so that it can stand for a string.
class B
  def self._load(text)
    text
  end
end

File.open(ARGV[0]).each_line do |line|
  hex = line.strip
  next if hex.empty?
  begin
    Marshal.load([hex].pack("H*"))
    puts "ok"
  rescue Exception => e
    puts "!#{e.class}"
  end
end
