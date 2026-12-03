# Loads every file `cross_dump.rb` wrote, and prints what this Ruby makes of it.
#
#   ruby cross_load.rb <dir>
require File.join(File.dirname(__FILE__), "cross_defs")
$stderr.reopen($stdout)
Dir.entries(ARGV[0]).sort.each do |entry|
  next unless entry =~ /\.bin\z/
  begin
    v = Marshal.load(File.open(File.join(ARGV[0], entry), "rb") { |f| f.read })
  rescue Exception => e
    puts "#{entry[0..-5]}\t!#{e.class}: #{e.message.to_s.gsub(/\s+/, ' ')[0, 60]}"
    next
  end
  begin
    puts "#{entry[0..-5]}\t#{d(v)}"
  rescue Exception => e
    puts "#{entry[0..-5]}\t?describe #{e.class}: #{e.message.to_s[0, 60]}"
  end
end
