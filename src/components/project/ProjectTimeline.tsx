import { useState } from "react";
import { supabase } from "@/integrations/supabase/client";
import { useToast } from "@/hooks/use-toast";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Button } from "@/components/ui/button";
import { Calendar } from "@/components/ui/calendar";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { Calendar as CalendarIcon, Clock } from "lucide-react";
import { format } from "date-fns";
import { cn, getErrorMessage } from "@/lib/utils";

interface ProjectTimelineProps {
  projectId: string;
  startDate: string | null;
  deadline: string | null;
  isCreator: boolean;
  onUpdate: () => void;
}

const ProjectTimeline = ({ projectId, startDate, deadline, isCreator, onUpdate }: ProjectTimelineProps) => {
  const { toast } = useToast();
  const [start, setStart] = useState<Date | undefined>(
    startDate ? new Date(startDate) : undefined
  );
  const [end, setEnd] = useState<Date | undefined>(
    deadline ? new Date(deadline) : undefined
  );
  const isDateRangeInvalid = Boolean(
    start && end && end.getTime() < start.getTime()
  );

  const handleUpdateTimeline = async () => {
    if (isDateRangeInvalid) {
      toast({
        variant: "destructive",
        title: "Invalid dates",
        description: "Deadline must be on or after the start date.",
      });
      return;
    }

    try {
      const { error } = await supabase
        .from("projects")
        .update({
          start_date: start ? format(start, "yyyy-MM-dd") : null,
          deadline: end ? format(end, "yyyy-MM-dd") : null,
        })
        .eq("id", projectId);

      if (error) throw error;

      toast({
        title: "Success",
        description: "Timeline updated successfully",
      });

      onUpdate();
    } catch (error: unknown) {
      toast({
        variant: "destructive",
        title: "Error",
        description: getErrorMessage(error),
      });
    }
  };

  const getDaysRemaining = () => {
    if (!end) return null;
    const today = new Date();
    const endDate = new Date(end);
    const diff = Math.ceil((endDate.getTime() - today.getTime()) / (1000 * 60 * 60 * 24));
    return diff;
  };

  const daysRemaining = getDaysRemaining();

  return (
    <Card className="glass">
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <Clock className="h-5 w-5" />
          Project Timeline
        </CardTitle>
      </CardHeader>
      <CardContent className="space-y-4">
        <div className="grid gap-4 md:grid-cols-2">
          <div className="space-y-2">
            <label className="text-sm font-medium">Start Date</label>
            <Popover>
              <PopoverTrigger asChild>
                <Button
                  variant="outline"
                  className={cn(
                    "w-full justify-start text-left font-normal",
                    !start && "text-muted-foreground"
                  )}
                  disabled={!isCreator}
                >
                  <CalendarIcon className="mr-2 h-4 w-4" />
                  {start ? format(start, "PPP") : <span>Pick a date</span>}
                </Button>
              </PopoverTrigger>
              <PopoverContent className="w-auto p-0" align="start">
                <Calendar
                  mode="single"
                  selected={start}
                  onSelect={setStart}
                  initialFocus
                  className="pointer-events-auto"
                />
              </PopoverContent>
            </Popover>
          </div>

          <div className="space-y-2">
            <label className="text-sm font-medium">Deadline</label>
            <Popover>
              <PopoverTrigger asChild>
                <Button
                  variant="outline"
                  className={cn(
                    "w-full justify-start text-left font-normal",
                    !end && "text-muted-foreground"
                  )}
                  disabled={!isCreator}
                >
                  <CalendarIcon className="mr-2 h-4 w-4" />
                  {end ? format(end, "PPP") : <span>Pick a date</span>}
                </Button>
              </PopoverTrigger>
              <PopoverContent className="w-auto p-0" align="start">
                <Calendar
                  mode="single"
                  selected={end}
                  onSelect={setEnd}
                  initialFocus
                  disabled={(date) => start ? date < start : false}
                  className="pointer-events-auto"
                />
              </PopoverContent>
            </Popover>
          </div>
        </div>

        {isDateRangeInvalid && (
          <p className="text-sm text-destructive">
            Deadline must be on or after the start date.
          </p>
        )}

        {daysRemaining !== null && !isDateRangeInvalid && (
          <div className={cn(
            "p-3 rounded-lg text-center",
            daysRemaining < 0 ? "bg-destructive/10 text-destructive" :
            daysRemaining <= 7 ? "bg-yellow-500/10 text-yellow-600" :
            "bg-primary/10 text-primary"
          )}>
            {daysRemaining < 0 ? (
              <p className="font-medium">Overdue by {Math.abs(daysRemaining)} days</p>
            ) : daysRemaining === 0 ? (
              <p className="font-medium">Due today!</p>
            ) : (
              <p className="font-medium">{daysRemaining} days remaining</p>
            )}
          </div>
        )}

        {isCreator && (
          <Button
            onClick={handleUpdateTimeline}
            className="w-full"
            disabled={isDateRangeInvalid}
          >
            Update Timeline
          </Button>
        )}
      </CardContent>
    </Card>
  );
};

export default ProjectTimeline;
