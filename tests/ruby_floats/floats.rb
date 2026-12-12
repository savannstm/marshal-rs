# How this Ruby writes and reads floats: for a fixed set of doubles, the bits of each and its Marshal dump, and what it
# loads from a dump. `tests/ruby_floats.rs` runs it on every Ruby it is given; the result is the reference for any
# change to how floats are written or read.
#
#   ruby floats.rb dump            one line per double: "<bits> <dump>", both in hex
#   ruby floats.rb load <file>     one line per hex dump in <file>: "ok <bits>", or "!<error class>"
#
# Bits are big-endian IEEE 754. The script is Ruby 1.8 syntax, so every Ruby from 1.8.1 up can run it.

$stdout.sync = true

def bits_of(value)
  [value].pack("G").unpack("H*")[0]
end

def hex_of(bytes)
  bytes.unpack("H*")[0]
end

VALUES = [
  0.0, -0.0, 1.0, -1.0, 0.1, 0.3, 1.0 / 3, 1.5, 2.5, 100.0, -100.0, 12.5, 1e2, 1e16, 1e17, 1e21, 1e22, 1e23, 1e100,
  1e-5, 1.5e-5, 1.5e-9, 0.001, 0.0001, 0.1 + 0.2, 2.675, 4.35, 82661585802976.62, 123456789012345.0,
  5e-324, 2.2250738585072014e-308, 1.7976931348623157e308,
  1.0 / 0.0, -1.0 / 0.0, 0.0 / 0.0
]

# Seeded, so every Ruby is given the same doubles: random bit patterns, and random magnitudes from 1e-6 to 1e13.
srand(1234)
300.times do |index|
  value = if index % 2 == 0
    [rand(1 << 32), rand(1 << 32)].pack("NN").unpack("G")[0]
  else
    rand * (10 ** (rand(20) - 6))
  end
  VALUES << value unless value != value || value.abs == 1.0 / 0.0
end

case ARGV[0]
when "dump"
  VALUES.each do |value|
    puts "#{bits_of(value)} #{hex_of(Marshal.dump(value))}"
  end
when "load"
  File.open(ARGV[1], "r") do |file|
    file.each_line do |line|
      begin
        value = Marshal.load([line.strip].pack("H*"))
        if value.is_a?(Float)
          puts "ok #{bits_of(value)}"
        else
          puts "!not a float: #{value.class}"
        end
      rescue Exception => e
        puts "!#{e.class}"
      end
    end
  end
else
  abort "usage: ruby floats.rb dump | load <file>"
end
