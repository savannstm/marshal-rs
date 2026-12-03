# Which core and stdlib objects can be dumped at all: one "ID<TAB>result" line each. A script of its own, since 1.8.1
# crashes when this follows `probe.rb` in one process. Ruby 1.8.1 syntax.
$stdout.sync = true
$stderr.reopen($stdout)

# [name, expression, library]. Only the first byte is printed on success: some contents differ from run to run.
SWEEP = []
def sweep(name, expression, library = nil) SWEEP << [name, expression, library] end

%w[Exception StandardError Interrupt SystemExit NameError NoMethodError StopIteration KeyError FrozenError SyntaxError
   LoadError EncodingError Encoding::UndefinedConversionError Encoding::InvalidByteSequenceError LocalJumpError
   NoMemoryError SystemStackError ThreadError FiberError ClosedQueueError ZeroDivisionError FloatDomainError EOFError
   NoMatchingPatternKeyError].each { |c| sweep(c, "#{c}.new('m')") }
sweep "signal_exception", "SignalException.new('INT')"
sweep "errno", "Errno::ENOENT.new('x')"
sweep "uncaught_throw", "UncaughtThrowError.new(:t, 1, 'u')"
sweep "range_endless", "eval('(1..)')"
sweep "range_beginless", "eval('(..1)')"
sweep "enumerator", "[1].each"
sweep "enumerator_new", "Enumerator.new { }"
sweep "enumerator_lazy", "[1].lazy"
sweep "arithmetic_sequence", "1.step(10, 2)"
sweep "proc", "proc { }"
sweep "unbound_method", "Object.instance_method(:to_s)"
sweep "binding", "binding"
sweep "file_stat", "File.stat('.')"
sweep "thread", "Thread.current"
sweep "thread_group", "ThreadGroup.new"
sweep "mutex", "Mutex.new"
sweep "queue", "Thread::Queue.new"
sweep "condition_variable", "Thread::ConditionVariable.new"
sweep "match_data", "'a'.match(/a/)"
sweep "fiber", "Fiber.new { }"
sweep "weak_map", "ObjectSpace::WeakMap.new"
sweep "ractor", "Ractor.current"
sweep "process_times", "Process.times"
sweep "process_status", "system('exit 0'); $?"
sweep "env", "ENV"
sweep "argf", "ARGF"
sweep "main", "TOPLEVEL_BINDING.eval('self')"
sweep "basic_object", "BasicObject.new"
sweep "random", "Random.new(1)"
sweep "encoding_converter", "Encoding::Converter.new('utf-8', 'euc-jp')"
sweep "trace_point", "TracePoint.new(:line) { }"
sweep "backtrace_location", "caller_locations(0)[0]"
sweep "instruction_sequence", "RubyVM::InstructionSequence.compile('1')"
sweep "monitor", "Monitor.new", "monitor"
sweep "sorted_set", "SortedSet.new([1])", "set"
sweep "ostruct", "OpenStruct.new(:a => 1)", "ostruct"
sweep "date", "Date.new(2000, 1, 2)", "date"
sweep "datetime", "DateTime.new(2000, 1, 2, 3, 4, 5)", "date"
sweep "bigdecimal", "RUBY_VERSION < '2.0' ? BigDecimal.new('1.5') : BigDecimal('1.5')", "bigdecimal"
sweep "pathname", "Pathname.new('a')", "pathname"
sweep "uri", "URI.parse('http://x/y')", "uri"
sweep "ipaddr", "IPAddr.new('127.0.0.1')", "ipaddr"
sweep "matrix", "Matrix[[1]]", "matrix"
sweep "vector", "Vector[1]", "matrix"
sweep "stringio", "StringIO.new('x')", "stringio"
sweep "string_scanner", "StringScanner.new('x')", "strscan"
sweep "delegator", "SimpleDelegator.new(1)", "delegate"
sweep "singleton_instance", "Object.const_set(:Sg, Class.new { include Singleton }); Sg.instance", "singleton"
sweep "logger", "Logger.new(nil)", "logger"
sweep "digest", "Digest::MD5.new", "digest/md5"

SWEEP.each do |name, expression, library|
  result =
    begin
      require library if library
      "dumps #{Marshal.dump(eval(expression))[2, 1]}"
    rescue LoadError
      "no library"
    rescue Exception => e
      "!#{e.class}"
    end
  puts "D78.#{name}\t#{result}"
end
