# Prints "<the double's bits> <its dump>", both in hex, for many doubles: what `push_f64` has to write and `as_f64`
# has to read. Ruby 1.8.1 syntax.
GC.disable # 1.8.1 collects objects this loop still uses
srand(1234)
def show(value)
  puts "#{[value].pack('G').unpack('H*')[0]} #{Marshal.dump(value).unpack('H*')[0]}"
end
count = 0
while count < 100000
  value =
    case count % 4
    when 0 then [rand(2**32), rand(2**32)].pack("NN").unpack("G")[0]
    when 1 then rand * (10.0**(rand(40) - 20))
    when 2 then (rand(2000000) - 1000000) / (10.0**rand(8))
    else rand(2**53).to_f * (10.0**rand(30))
    end
  next if value != value
  show(value)
  count += 1
end
[0.0, -0.0, 1.0 / 0.0, -1.0 / 0.0, 1.0, -1.0, 1e-4, 1e-5, 1e16, 1e17, 1e21, 1e22].each { |special| show(special) }
puts "done"
