# Is the text before the NUL of an old float already the whole value?
#
#   ruby float_tails.rb write <file>   dumps 100000 doubles with this Ruby
#   ruby float_tails.rb read <file>    loads them, and counts those whose text alone gives another double
if ARGV[0] == "write"
  srand(1234)
  out = []
  n = 0
  while out.size < 100000
    v = [rand(2**32), rand(2**32)].pack("LL").unpack("d")[0]
    v = rand * (10 ** (rand(20) - 6)) if out.size % 2 == 0
    next if v != v || v.abs == 1.0/0.0
    out << Marshal.dump(v)
  end
  File.open(ARGV[1], "wb") { |f| f.write(out.map { |d| [d.size].pack("N") + d }.join) }
else
  data = File.open(ARGV[1], "rb") { |f| f.read }
  at = total = tailed = text_differs = 0
  while at < data.bytesize
    len = data.byteslice(at, 4).unpack("N")[0]
    d = data.byteslice(at + 4, len)
    at += 4 + len
    v = Marshal.load(d)
    body = d.byteslice(4, d.bytesize - 4)
    text, tail = body.split("\0".b, 2)
    total += 1
    tailed += 1 if tail
    t = text == "-0" ? -0.0 : Float(text) rescue nil
    text_differs += 1 unless t && [t].pack("E") == [v].pack("E")
  end
  puts "floats=#{total} with_tail=#{tailed} text_alone_differs_from_load=#{text_differs}"
end
